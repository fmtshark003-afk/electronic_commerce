import { readFile, stat } from "node:fs/promises";
import path from "node:path";

const dist = path.resolve("dist");
const htmlPath = path.join(dist, "index.html");
const html = await readFile(htmlPath, "utf8");

if (/https?:\/\/(?:localhost|127\.0\.0\.1):1420/i.test(html)) {
  throw new Error("Packaged index.html still references the Vite development server.");
}
if (/(?:src|href)="\/(?:src\/main\.ts|assets\/)/i.test(html)) {
  throw new Error("Packaged asset URL is root-absolute; Tauri requires relative frontend asset URLs.");
}

const refs = [...html.matchAll(/(?:src|href)="([^"]+)"/g)].map((match) => match[1]);
const localRefs = refs.filter((ref) => !/^(?:[a-z]+:|#|data:)/i.test(ref));
if (localRefs.length === 0) throw new Error("No local JS/CSS assets were found in dist/index.html.");

for (const ref of localRefs) {
  const relative = decodeURIComponent(ref.split(/[?#]/, 1)[0]);
  const resolved = path.resolve(dist, relative);
  if (!resolved.startsWith(dist + path.sep)) throw new Error(`Asset escapes dist/: ${ref}`);
  const info = await stat(resolved).catch(() => null);
  if (!info?.isFile() || info.size === 0) throw new Error(`Missing or empty packaged asset: ${ref}`);
}
console.log(`PASS: ${localRefs.length} relative frontend asset(s) exist in dist/.`);
