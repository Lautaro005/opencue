#!/usr/bin/env node
// Opens OpenCue in the browser, with no Rust and nothing installed on the system:
//   node scripts/preview.mjs
//   app      http://127.0.0.1:1420   the real UI on sample data (apps/desktop/src/lib/mock.ts)
//   website  http://127.0.0.1:4180   the site/ folder, as GitHub Pages serves it
// Stop both with Ctrl+C.
import { spawn, spawnSync } from "node:child_process";
import { createReadStream, existsSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, extname, join, normalize, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const app = join(root, "apps", "desktop");
const site = join(root, "site");
const SITE_PORT = Number(process.env.SITE_PORT) || 4180;
const win = process.platform === "win32";

if (!existsSync(join(app, "node_modules", "vite"))) {
  console.log("Installing the app's packages (first time only)...");
  const r = spawnSync("npm", ["ci"], { cwd: app, stdio: "inherit", shell: win });
  if (r.status !== 0) process.exit(r.status ?? 1);
}

const TYPES = {
  ".html": "text/html; charset=utf-8", ".css": "text/css; charset=utf-8", ".js": "text/javascript; charset=utf-8",
  ".svg": "image/svg+xml", ".png": "image/png", ".webp": "image/webp", ".jpg": "image/jpeg", ".woff2": "font/woff2",
  ".txt": "text/plain; charset=utf-8", ".sh": "text/plain; charset=utf-8", ".ps1": "text/plain; charset=utf-8",
};
const server = createServer((req, res) => {
  let path;
  try {
    path = normalize(join(site, decodeURIComponent(new URL(req.url, "http://x").pathname).replace(/^\/opencue(?=\/|$)/, "")));
  } catch {
    return res.writeHead(400).end();
  }
  if (path !== site && !path.startsWith(site + sep)) return res.writeHead(403).end();
  if (existsSync(path) && statSync(path).isDirectory()) path = join(path, "index.html");
  const found = existsSync(path);
  const file = found ? path : join(site, "404.html");
  res.writeHead(found ? 200 : 404, { "content-type": TYPES[extname(file)] ?? "application/octet-stream", "cache-control": "no-store" });
  createReadStream(file).pipe(res);
});
server.on("error", (e) => {
  console.error(e.code === "EADDRINUSE" ? `Port ${SITE_PORT} is busy. Try: SITE_PORT=4181 node scripts/preview.mjs` : e.message);
  stop(1);
});
server.listen(SITE_PORT, "127.0.0.1", () => console.log(`\n  Website  http://127.0.0.1:${SITE_PORT}\n  App      http://127.0.0.1:1420\n`));

const vite = spawn(process.execPath, [join(app, "node_modules", "vite", "bin", "vite.js"), "--host", "127.0.0.1"], { cwd: app, stdio: ["ignore", "inherit", "inherit"] });
vite.on("exit", (code) => stop(code ?? 0));

function stop(code) {
  vite?.kill();
  server.close();
  process.exit(code);
}
process.on("SIGINT", () => stop(0));
process.on("SIGTERM", () => stop(0));
