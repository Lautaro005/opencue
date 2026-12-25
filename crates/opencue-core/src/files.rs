//! Files shared in chats and groups. The user attaches files to a message (they are stored in the
//! data folder and copied into each agent's workspace); agents send files back with `share_file`.

use std::path::Path;

use base64::Engine;

use crate::db::new_id;
use crate::models::*;
use crate::providers::ImageData;
use crate::tools::{arg_str, arg_u64, ToolOutput};
use crate::Core;

/// Largest file the app accepts in a chat.
pub const MAX_FILE_BYTES: usize = 25 * 1024 * 1024;
/// Where the text of a document is kept, in the file's own folder. (Shared files can't have this
/// name: `clean_name` drops the leading dot.)
const TEXT_COPY: &str = ".opencue-text";
/// Images larger than this are described instead of sent to the model.
const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;

/// How much of the files in a chat an agent sees in the messages themselves.
#[derive(Clone, Copy)]
pub(crate) struct FileView {
    /// Characters of each file's text shown in full.
    pub inline: usize,
    /// It can ask for the rest with `read_attachment`.
    pub tool: bool,
    /// It has a computer, where the files are too.
    pub workspace: bool,
}

/// The first place at or after `offset` where `what` appears (any case), in characters, with a
/// little of what comes before it.
fn find_from(text: &str, what: &str, offset: usize) -> Option<usize> {
    let lower = |s: &str| -> Vec<char> {
        s.chars()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect()
    };
    let (hay, needle) = (lower(text), lower(what.trim()));
    if needle.is_empty() || hay.len() < needle.len() || offset > hay.len() {
        return None;
    }
    hay[offset..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|i| (offset + i).saturating_sub(200).max(offset))
}

/// Keep only a plain file name: no folders, no characters that break on Windows.
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "file".into()
    } else {
        cleaned.chars().take(120).collect()
    }
}

pub fn mime_for(name: &str) -> &'static str {
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" | "ts" | "tsx" | "jsx" | "py" | "rs" | "go" | "java" | "c" | "h" | "cpp"
        | "sh" | "rb" | "php" | "sql" | "swift" | "kt" => "text/x-source",
        "json" | "ipynb" | "jsonl" | "geojson" => "application/json",
        "xml" => "application/xml",
        "yaml" | "yml" => "application/x-yaml",
        "toml" => "application/toml",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

pub fn human_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1024 * 1024 => format!("{:.1} MB", b as f64 / 1024.0 / 1024.0),
        b if b >= 1024 => format!("{} KB", b / 1024),
        b => format!("{b} B"),
    }
}

impl Core {
    /// Store one file from the UI and copy it into the workspaces of the agents in the thread.
    pub(crate) async fn store_attachment(
        &self,
        thread_id: &str,
        name: &str,
        bytes: &[u8],
    ) -> anyhow::Result<Attachment> {
        anyhow::ensure!(
            bytes.len() <= MAX_FILE_BYTES,
            "{name} is larger than {}",
            human_size(MAX_FILE_BYTES as u64)
        );
        let name = clean_name(name);
        let att = Attachment {
            id: new_id(),
            mime: mime_for(&name).to_string(),
            size: bytes.len() as u64,
            name,
            artifact: None,
        };
        let path = self.paths().attachment_file(&att.id, &att.name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, bytes)?;
        for agent_id in self.thread_agents(thread_id).await? {
            let Ok(agent) = self.store.get_agent(&agent_id).await else {
                continue;
            };
            let dir = self.workspace_for(&agent).join("files");
            if std::fs::create_dir_all(&dir).is_ok() {
                let _ = std::fs::copy(&path, dir.join(&att.name));
            }
        }
        Ok(att)
    }

    pub(crate) async fn decode_attachments(
        &self,
        thread_id: &str,
        files: &[NewAttachment],
    ) -> anyhow::Result<Vec<Attachment>> {
        let mut out = Vec::with_capacity(files.len());
        for f in files {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(f.data.trim())
                .map_err(|_| anyhow::anyhow!("{} could not be read", f.name))?;
            out.push(self.store_attachment(thread_id, &f.name, &bytes).await?);
        }
        Ok(out)
    }

    async fn thread_agents(&self, thread_id: &str) -> anyhow::Result<Vec<String>> {
        Ok(match self.store.get_group(thread_id).await? {
            Some(g) => g.members.into_iter().map(|m| m.agent_id).collect(),
            None => vec![thread_id.to_string()],
        })
    }

    /// Every file shared in a chat, newest first.
    pub async fn thread_files(&self, thread_id: &str) -> anyhow::Result<Vec<SharedFile>> {
        Ok(self
            .store
            .thread_files(thread_id)
            .await?
            .into_iter()
            .map(|(attachment, m)| SharedFile {
                attachment,
                message_id: m.id,
                agent_id: m.agent_id,
                created_at: m.created_at,
            })
            .collect())
    }

    pub async fn attachment(&self, id: &str) -> anyhow::Result<(Attachment, std::path::PathBuf)> {
        let a = self.store.find_attachment(id).await?;
        let path = self.paths().attachment_file(&a.id, &a.name);
        anyhow::ensure!(path.exists(), "{} is no longer on disk", a.name);
        Ok((a, path))
    }

    pub async fn read_attachment(&self, id: &str) -> anyhow::Result<(Attachment, Vec<u8>)> {
        let (a, path) = self.attachment(id).await?;
        Ok((a, std::fs::read(path)?))
    }

    /// Store a file made inside the app (a screenshot) next to the ones people share.
    pub(crate) fn keep_file(&self, name: &str, bytes: &[u8]) -> anyhow::Result<Attachment> {
        let name = clean_name(name);
        let att = Attachment {
            id: new_id(),
            mime: mime_for(&name).to_string(),
            size: bytes.len() as u64,
            name,
            artifact: None,
        };
        let path = self.paths().attachment_file(&att.id, &att.name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, bytes)?;
        Ok(att)
    }

    /// The files an agent wants to give to a page: shared in this chat (by name or id), or in its
    /// workspace. The ones from the workspace are copied, so what the user approves is what goes.
    pub(crate) async fn files_to_upload(
        &self,
        thread_id: &str,
        agent: &Agent,
        names: &[String],
    ) -> anyhow::Result<Vec<Attachment>> {
        let shared = self.store.thread_files(thread_id).await?;
        let mut out: Vec<Attachment> = vec![];
        for wanted in names {
            let plain = clean_name(wanted).to_lowercase();
            let exact = shared
                .iter()
                .find(|(a, _)| a.id == *wanted || a.name == *wanted);
            // A path is the workspace's; a bare name may be either, the chat's first.
            let (bytes, name) = match exact {
                Some((a, _)) => {
                    out.push(a.clone());
                    continue;
                }
                None => match self.workspace_file(agent, wanted).await {
                    Ok(found) => found,
                    Err(e) => match shared.iter().find(|(a, _)| a.name.to_lowercase() == plain) {
                        Some((a, _)) => {
                            out.push(a.clone());
                            continue;
                        }
                        None => anyhow::bail!(
                            "“{wanted}” is not a file of this chat or of your workspace ({e:#}). Files of the chat: {}",
                            if shared.is_empty() {
                                "none".into()
                            } else {
                                shared
                                    .iter()
                                    .take(30)
                                    .map(|(a, _)| a.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            }
                        ),
                    },
                },
            };
            out.push(self.keep_file(&name, &bytes)?);
        }
        Ok(out)
    }

    /// A file of the agent's workspace: its bytes and its name.
    async fn workspace_file(&self, agent: &Agent, rel: &str) -> anyhow::Result<(Vec<u8>, String)> {
        let cfg = self.computer_config().await;
        let computer = self.computer_for(agent, &cfg);
        let bytes = if agent.settings.computer == crate::computer::ComputerBackend::Space {
            let cancel = tokio_util::sync::CancellationToken::new();
            computer.read(rel, &cancel).await?.into_bytes()
        } else {
            let path = computer.resolve(rel)?;
            anyhow::ensure!(path.is_file(), "{rel} is not a file in your workspace");
            std::fs::read(&path)?
        };
        let name = Path::new(rel.trim())
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        anyhow::ensure!(
            bytes.len() <= MAX_FILE_BYTES,
            "{name} is larger than {}",
            human_size(MAX_FILE_BYTES as u64)
        );
        Ok((bytes, clean_name(&name)))
    }

    /// The text of a shared file. What takes work to get out (PDF, Office, notebooks) is kept next
    /// to the file, failures included, so it is worked out once.
    pub(crate) async fn attachment_text(&self, a: &Attachment) -> anyhow::Result<String> {
        const FAILED: char = '\u{0}';
        let path = self.paths().attachment_file(&a.id, &a.name);
        let kept = crate::reader::is_document(&a.name).then(|| path.with_file_name(TEXT_COPY));
        let name = a.name.clone();
        let work = tokio::task::spawn_blocking(move || -> Result<String, String> {
            if let Some(text) = kept.as_ref().and_then(|k| std::fs::read_to_string(k).ok()) {
                return match text.strip_prefix(FAILED) {
                    Some(e) => Err(e.to_string()),
                    None => Ok(text),
                };
            }
            let bytes = std::fs::read(&path).map_err(|_| "it is no longer on disk".to_string())?;
            let out = crate::reader::text_of(&name, &bytes).map_err(|e| format!("{e:#}"));
            if let Some(k) = kept {
                let _ = std::fs::write(
                    k,
                    match &out {
                        Ok(t) => t.clone(),
                        Err(e) => format!("{FAILED}{e}"),
                    },
                );
            }
            out
        });
        match tokio::time::timeout(std::time::Duration::from_secs(60), work).await {
            Ok(Ok(r)) => r.map_err(|e| anyhow::anyhow!("{}: {e}", a.name)),
            Ok(Err(_)) => anyhow::bail!("{}: this file is damaged", a.name),
            Err(_) => anyhow::bail!("{}: it takes too long to read", a.name),
        }
    }

    /// How a message's files reach the model: a note per file, their text up to `view.inline`
    /// characters (and how to read the rest), and pictures as images.
    pub(crate) async fn describe_attachments(
        &self,
        atts: &[Attachment],
        with_images: bool,
        view: &FileView,
    ) -> (String, Vec<ImageData>) {
        let mut text = String::new();
        let mut images = Vec::new();
        for a in atts {
            text.push_str(&format!(
                "\n\n[File: {} ({}, {})",
                a.name,
                a.mime,
                human_size(a.size),
            ));
            if view.workspace {
                text.push_str(&format!(
                    " — also saved in your workspace as files/{}",
                    a.name
                ));
            }
            text.push(']');
            if a.is_image() {
                if !with_images {
                    continue;
                }
                match self.picture(a) {
                    Some(img) => images.push(img),
                    None => text.push_str("\n(this picture is too big to be shown to you)"),
                }
                continue;
            }
            // What an agent made itself is in the chat already; only its plain text is repeated.
            if a.artifact.is_some() && !(a.is_text() || a.mime == "text/x-source") {
                continue;
            }
            let body = match self.attachment_text(a).await {
                Ok(t) => t,
                Err(e) => {
                    text.push_str(&format!("\n(can't be read: {e:#})"));
                    continue;
                }
            };
            let body = body.trim_end();
            let total = body.chars().count();
            if total <= view.inline {
                text.push_str(&format!("\n```\n{body}\n```"));
                continue;
            }
            // With a way to read the rest, a taste is enough.
            let head = if view.tool {
                view.inline.min(2_000)
            } else {
                view.inline
            };
            let start: String = body.chars().take(head).collect();
            text.push_str(&format!("\n```\n{start}\n```\n"));
            text.push_str(&if view.tool {
                format!(
                    "[the first {head} of {total} characters: call `read_attachment` with file \"{}\" and offset {head} (or find) for the rest]",
                    a.name
                )
            } else {
                format!("[the first {head} of {total} characters: the rest doesn't fit]")
            });
        }
        (text, images)
    }

    /// A shared picture ready for a model, unless it is too big.
    pub(crate) fn picture(&self, a: &Attachment) -> Option<ImageData> {
        if !a.is_image() || a.size > MAX_IMAGE_BYTES {
            return None;
        }
        let bytes = std::fs::read(self.paths().attachment_file(&a.id, &a.name)).ok()?;
        Some(ImageData {
            mime: a.mime.clone(),
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
        })
    }

    /// `read_attachment`: the files of one chat, and nothing outside it.
    pub(crate) async fn read_attachment_tool(
        &self,
        thread_id: &str,
        args: &serde_json::Value,
        limit: usize,
    ) -> anyhow::Result<ToolOutput> {
        let files = self.store.thread_files(thread_id).await?;
        let wanted = arg_str(args, "file").map(str::trim).unwrap_or_default();
        let list = || {
            files
                .iter()
                .take(60)
                .map(|(a, _)| format!("- {} ({}, {})", a.name, a.mime, human_size(a.size)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        if files.is_empty() {
            return Ok("No files have been shared in this chat.".to_string().into());
        }
        if wanted.is_empty() {
            return Ok(format!("Files in this chat, newest first:\n{}", list()).into());
        }
        // Models sometimes pass the workspace path or a different case.
        let plain = clean_name(wanted).to_lowercase();
        let found = files
            .iter()
            .find(|(a, _)| a.id == wanted || a.name == wanted)
            .or_else(|| files.iter().find(|(a, _)| a.name.to_lowercase() == plain))
            .map(|(a, _)| a.clone())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "there is no file called “{wanted}” in this chat. These are the ones shared here:\n{}",
                    list()
                )
            })?;
        if found.is_image() {
            anyhow::ensure!(
                found.size <= MAX_IMAGE_BYTES,
                "{} is too big to be shown to you ({}; up to {})",
                found.name,
                human_size(found.size),
                human_size(MAX_IMAGE_BYTES)
            );
            return Ok(ToolOutput {
                text: format!("The picture {} is attached to this result.", found.name),
                files: vec![found],
            });
        }
        let text = self.attachment_text(&found).await?;
        let total = text.chars().count();
        let mut offset = arg_u64(args, "offset").unwrap_or(0) as usize;
        if let Some(what) = arg_str(args, "find").filter(|w| !w.trim().is_empty()) {
            offset = find_from(&text, what, offset).ok_or_else(|| {
                anyhow::anyhow!(
                    "“{what}” is not in {} from character {offset} on",
                    found.name
                )
            })?;
        }
        anyhow::ensure!(
            offset < total || total == 0,
            "{} has {total} characters: there is nothing at {offset}",
            found.name
        );
        let part: String = text.chars().skip(offset).take(limit).collect();
        let end = offset + part.chars().count();
        let mut out = format!(
            "{} ({}), characters {offset} to {end} of {total}\n\n{part}",
            found.name, found.mime
        );
        if end < total {
            out.push_str(&format!("\n…[continues: offset {end}]"));
        }
        Ok(out.into())
    }

    /// `share_file`: attach a file from the agent's workspace to a new message in the chat.
    pub(crate) async fn share_workspace_file(
        &self,
        thread_id: &str,
        agent: &Agent,
        rel: &str,
        caption: &str,
    ) -> anyhow::Result<Attachment> {
        let (bytes, name) = self.workspace_file(agent, rel).await?;
        let att = self.keep_file(&name, &bytes)?;
        let mut m = crate::runtime::new_message(
            thread_id,
            Role::Assistant,
            Some(&agent.id),
            caption.trim(),
        );
        m.attachments = vec![att.clone()];
        self.store.insert_message(&m).await?;
        self.emit(crate::CoreEvent::Message { message: m });
        Ok(att)
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SharedFile {
    pub attachment: Attachment,
    pub message_id: String,
    pub agent_id: Option<String>,
    pub created_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_and_safe() {
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("C:\\Users\\me\\a:b.txt"), "a_b.txt");
        assert_eq!(clean_name(".."), "file");
        assert_eq!(mime_for("Photo.JPG"), "image/jpeg");
        assert_eq!(human_size(2048), "2 KB");
    }
}
