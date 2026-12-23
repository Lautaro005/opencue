// Each Tauri npm package must be on the same major.minor as its Rust crate: `tauri build` refuses to
// run otherwise, and without this check that is only found out while the release is being built.
import { readFileSync } from "node:fs";

const root = new URL("../../", import.meta.url);
const lock = readFileSync(new URL("Cargo.lock", root), "utf8");
const npm = JSON.parse(readFileSync(new URL("apps/desktop/package-lock.json", root), "utf8")).packages;
const minor = (version) => version.split(".").slice(0, 2).join(".");

let bad = 0;
for (const [path, { version }] of Object.entries(npm)) {
  const name = path.match(/^node_modules\/@tauri-apps\/(api|plugin-.+)$/)?.[1];
  if (!name) continue;
  const crate = name === "api" ? "tauri" : `tauri-${name}`;
  const rust = lock.match(new RegExp(`name = "${crate}"\\r?\\nversion = "([^"]+)"`))?.[1];
  if (rust && minor(rust) === minor(version)) continue;
  console.error(`@tauri-apps/${name} is ${version}, but the crate ${crate} is ${rust ?? "missing"}`);
  bad++;
}
if (bad) process.exit(1);
console.log("Tauri npm packages and crates match.");
