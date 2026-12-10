import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const instance = "A";
const peer = "B";
const barrierDir = process.env.ELECTRONIC_COMMERCE_WDIO_BARRIER_DIR;
const customWorkspaceDir = process.env.ELECTRONIC_COMMERCE_WDIO_CUSTOM_WORKSPACE_DIR;
const invoke = (command, args) => browser.tauri.execute(({ core }, commandName, payload) => core.invoke(commandName, payload), command, args);
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function mark(name, payload = {}) {
  writeFileSync(join(barrierDir, name), JSON.stringify(payload, null, 2), { flag: "wx" });
}
async function waitForMarker(name, timeoutMs = 90000) {
  const path = join(barrierDir, name);
  const deadline = Date.now() + timeoutMs;
  while (!existsSync(path)) {
    if (Date.now() >= deadline) throw new Error(`Timed out waiting for ${name}`);
    await delay(100);
  }
  return JSON.parse(readFileSync(path, "utf8"));
}
function errorMessage(error) {
  return typeof error === "string" ? error : String(error?.message ?? error);
}
async function expectInvokeFailure(command, args) {
  let caught;
  try { await invoke(command, args); } catch (error) { caught = error; }
  assert.notEqual(caught, undefined, `${command} must reject`);
  return errorMessage(caught);
}
async function listTasks(fixture) {
  return invoke("list_collection_tasks", {
    statusFilter: "all",
    platformFilter: "taobao",
    search: fixture.itemId,
    limit: 20,
    offset: 0
  });
}
function assertLiveTaskPage(page, fixture) {
  assert.ok(Array.isArray(page.tasks));
  assert.ok(Number.isInteger(page.total) && page.total >= 1);
  assert.equal(page.limit, 20);
  assert.equal(page.offset, 0);
  for (const task of page.tasks) {
    assert.equal(typeof task.id, "string");
    assert.equal(typeof task.status, "string");
    assert.equal(typeof task.platform, "string");
  }
  assert.ok(
    page.tasks.some((task) => task.mediaId === fixture.mediaId && task.status === "downloading"),
    "read-only listing must expose the live downloading task"
  );
}
async function writeWorkspaceWithRetry(relativePath, content) {
  let lastError = "";
  for (let attempt = 0; attempt < 40; attempt += 1) {
    try {
      return await invoke("write_workspace_text", { relativePath, content });
    } catch (error) {
      lastError = errorMessage(error);
      if (!lastError.includes("另一个应用进程正在处理媒体或素材目录")) throw error;
      await delay(100);
    }
  }
  throw new Error(`workspace writer did not acquire the permit: ${lastError}`);
}

describe("G7.2-B real Tauri IPC — instance A", () => {
  it("executes IPC-01 through IPC-07 against independent OS processes", async () => {
    assert.ok(barrierDir);
    assert.ok(customWorkspaceDir);
    const status = await invoke("get_local_data_status");
    const runtime = await invoke("wdio_test_runtime_info");
    assert.equal(status.databaseReady, true);
    assert.ok(status.schemaVersion >= 7);
    assert.equal(status.appDataDir, runtime.appDataDir);
    assert.equal(runtime.webdriverPort, process.env.TAURI_WEBDRIVER_PORT);
    assert.ok(Number.isInteger(runtime.pid) && runtime.pid > 0);
    const runtimeRecord = {
      instance,
      pid: runtime.pid,
      appDataDir: runtime.appDataDir,
      schemaVersion: runtime.schemaVersion,
      webdriverPort: runtime.webdriverPort,
      databaseReady: status.databaseReady
    };
    const fixture = await invoke("wdio_test_seed_fixtures");
    mark("instance-A.json", { ...runtimeRecord, fixture });
    const peerRecord = await waitForMarker("instance-B.json");
    assert.notEqual(runtime.pid, peerRecord.pid);
    assert.notEqual(runtime.webdriverPort, peerRecord.webdriverPort);
    assert.equal(runtime.appDataDir, peerRecord.appDataDir);
    assert.equal(runtime.schemaVersion, peerRecord.schemaVersion);

    mark("ipc02-A-ready.json");
    await waitForMarker("ipc02-B-ready.json");
    for (let iteration = 0; iteration < 12; iteration += 1) assertLiveTaskPage(await listTasks(fixture), fixture);
    mark("ipc02-A-passed.json", { iterations: 12, liveMediaId: fixture.mediaId });
    await waitForMarker("ipc02-B-passed.json");

    await invoke("wdio_test_acquire_permit", { domain: "top-query" });
    mark("ipc03-A-held.json");
    await waitForMarker("ipc03-B-conflict.json");
    await invoke("wdio_test_release_permit", { domain: "top-query" });
    mark("ipc03-A-released.json");
    await waitForMarker("ipc03-B-verified.json");
    mark("ipc03-A-passed.json");
    await invoke("wdio_test_acquire_permit", { domain: "media-mutation" });
    mark("ipc04-A-held.json");
    await waitForMarker("ipc04-B-checked.json");
    await invoke("wdio_test_release_permit", { domain: "media-mutation" });
    mark("ipc04-A-released.json");
    await waitForMarker("ipc04-B-verified.json");
    mark("ipc04-A-passed.json");
    await invoke("wdio_test_acquire_permit", { domain: "media-mutation" });
    mark("ipc05-A-held.json");
    await waitForMarker("ipc05-B-checked.json");
    await invoke("wdio_test_release_permit", { domain: "media-mutation" });
    mark("ipc05-A-released.json");
    await waitForMarker("ipc05-B-verified.json");
    mark("ipc05-A-passed.json");

    mark("ipc07-A-ready.json");
    await waitForMarker("ipc07-B-ready.json");
    for (let iteration = 0; iteration < 10; iteration += 1) assertLiveTaskPage(await listTasks(fixture), fixture);
    const relativePath = `g72b-${instance}.txt`;
    const content = `G7.2-B IPC-07 ${instance} ${fixture.itemId}` + String.fromCharCode(10);
    const savedPath = await writeWorkspaceWithRetry(relativePath, content);
    assert.equal(readFileSync(savedPath, "utf8"), content);
    mark("ipc07-A-write-done.json", { savedPath, content });
    await waitForMarker("ipc07-B-write-done.json");
    const report = await invoke("wdio_test_database_report");
    assert.equal(report.integrityCheck, "ok");
    assert.equal(report.foreignKeyViolations, 0);
    assert.equal(report.reviewCount, 1);
    assert.equal(report.queryCount, 1);
    assert.equal(report.mediaCount, 1);
    mark("ipc07-A-passed.json", report);
    await waitForMarker("ipc07-B-passed.json");

    await invoke("wdio_test_acquire_permit", { domain: "media-mutation" });
    mark("ipc06-A-held.json", { pid: runtime.pid, appDataDir: runtime.appDataDir, webdriverPort: runtime.webdriverPort });
    await waitForMarker("ipc06-kill-now.json", 120000);
    await new Promise(() => {});
  });
});
