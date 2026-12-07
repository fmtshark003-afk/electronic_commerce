import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const forbiddenFrontendMarkers = [
  "wdioTauri",
  "plugin:wdio|",
  "wdio-webdriver:",
  "@wdio/tauri-plugin"
];

function walk(directory) {
  const files = [];
  for (const entry of readdirSync(directory)) {
    const path = join(directory, entry);
    const stat = statSync(path);
    if (stat.isDirectory()) files.push(...walk(path));
    else files.push(path);
  }
  return files;
}

for (const file of walk("dist")) {
  if (!/\.(?:js|html|css|json)$/i.test(file)) continue;
  const content = readFileSync(file, "utf8");
  for (const marker of forbiddenFrontendMarkers) {
    assert.equal(
      content.includes(marker),
      false,
      `Production frontend unexpectedly contains WDIO marker "${marker}" in ${file}`
    );
  }
}

const defaultCapability = JSON.parse(
  readFileSync("src-tauri/capabilities/default.json", "utf8")
);
assert.equal(
  defaultCapability.permissions.some((permission) => permission.startsWith("wdio")),
  false,
  "Production default capability must not grant WDIO permissions"
);

const productionConfig = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
assert.notEqual(
  productionConfig.app?.withGlobalTauri,
  true,
  "Production config must not enable the global Tauri API solely for WDIO"
);
assert.deepEqual(
  productionConfig.app?.security?.capabilities,
  ["default"],
  "Production config must explicitly allow only the default capability; otherwise Tauri auto-enables every file in capabilities/"
);

const rustSource = readFileSync("src-tauri/src/lib.rs", "utf8");
const wdioCommands = [...rustSource.matchAll(/fn (wdio_[a-zA-Z0-9_]+)\s*\(/g)].map((match) => match[1]);
assert.ok(wdioCommands.includes("wdio_test_runtime_info"), "WDIO runtime probe command must exist for test builds");
assert.ok(wdioCommands.includes("wdio_database_integrity_check"), "WDIO database integrity command must exist for test builds");
assert.ok(wdioCommands.includes("wdio_seed_collection_tasks"), "WDIO synthetic fixture command must exist for test builds");
for (const command of wdioCommands) {
  const commandIndex = rustSource.indexOf(`fn ${command}`);
  const commandGate = rustSource.lastIndexOf('#[cfg(feature = "wdio")]', commandIndex);
  assert.ok(
    commandGate >= 0 && commandIndex - commandGate < 300,
    `WDIO-only command ${command} must be feature-gated`
  );
}
const qaPluginIndex = rustSource.indexOf(".plugin(tauri_plugin_wdio::init())");
const qaPluginGate = rustSource.lastIndexOf('#[cfg(feature = "wdio")]', qaPluginIndex);
assert.ok(
  qaPluginIndex >= 0 && qaPluginGate >= 0 && qaPluginIndex - qaPluginGate < 200,
  "WDIO Rust plugin registration must be feature-gated"
);
const productionHandlerIndex = rustSource.indexOf('#[cfg(not(feature = "wdio"))]');
const productionHandlerEnd = rustSource.indexOf(".run(tauri::generate_context!())", productionHandlerIndex);
assert.ok(productionHandlerIndex >= 0 && productionHandlerEnd > productionHandlerIndex);
const productionHandler = rustSource.slice(productionHandlerIndex, productionHandlerEnd);
for (const command of wdioCommands) {
  assert.equal(
    productionHandler.includes(command),
    false,
    `Production invoke handler must not register WDIO-only command ${command}`
  );
}

const cargoTree = spawnSync(
  "cargo",
  [
    "tree",
    "--manifest-path",
    "src-tauri/Cargo.toml",
    "--locked",
    "--no-default-features",
    "-e",
    "normal"
  ],
  { encoding: "utf8" }
);
assert.equal(cargoTree.status, 0, cargoTree.stderr || "cargo tree failed");
assert.equal(
  cargoTree.stdout.includes("tauri-plugin-wdio"),
  false,
  "Production Cargo dependency graph unexpectedly includes the WDIO execute plugin"
);
assert.equal(
  cargoTree.stdout.includes("tauri-plugin-wdio-webdriver"),
  false,
  "Production Cargo dependency graph unexpectedly includes the embedded WebDriver plugin"
);

console.log("Production WDIO isolation audit passed.");
