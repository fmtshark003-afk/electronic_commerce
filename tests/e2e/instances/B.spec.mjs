import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const instance = "B";
const peer = "A";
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

describe("G7.2-B real Tauri IPC — instance B", () => {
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
    const owner = await waitForMarker("instance-A.json");
    const fixture = owner.fixture;
    mark("instance-B.json", runtimeRecord);
    const peerRecord = owner;
    assert.notEqual(runtime.pid, peerRecord.pid);
    assert.notEqual(runtime.webdriverPort, peerRecord.webdriverPort);
    assert.equal(runtime.appDataDir, peerRecord.appDataDir);
    assert.equal(runtime.schemaVersion, peerRecord.schemaVersion);

    mark("ipc02-B-ready.json");
    await waitForMarker("ipc02-A-ready.json");
    for (let iteration = 0; iteration < 12; iteration += 1) assertLiveTaskPage(await listTasks(fixture), fixture);
    mark("ipc02-B-passed.json", { iterations: 12, liveMediaId: fixture.mediaId });
    await waitForMarker("ipc02-A-passed.json");

    await waitForMarker("ipc03-A-held.json");
    const topConflict = await expectInvokeFailure("delete_taobao_review_history", { itemInput: fixture.itemInput });
    assert.ok(topConflict.includes("另一个应用进程正在查询或清除淘宝评价数据"), `unexpected TOP-query conflict: ${topConflict}`);
    mark("ipc03-B-conflict.json", { message: topConflict });
    await waitForMarker("ipc03-A-released.json");
    const snapshotAfterTop = await invoke("get_taobao_review_snapshot", { itemInput: fixture.itemInput });
    assert.equal(snapshotAfterTop.storedCount, 1);
    assert.equal(snapshotAfterTop.history.length, 1);
    assert.equal(snapshotAfterTop.media.length, 1);
    mark("ipc03-B-verified.json", { storedCount: snapshotAfterTop.storedCount, historyCount: snapshotAfterTop.history.length, mediaCount: snapshotAfterTop.media.length });
    await waitForMarker("ipc04-A-held.json");
    const livePage = await listTasks(fixture);
    assertLiveTaskPage(livePage, fixture);
    const mediaConflict = await expectInvokeFailure("delete_taobao_review_history", { itemInput: fixture.itemInput });
    assert.ok(mediaConflict.includes("另一个应用进程正在处理媒体或素材目录"), `unexpected media conflict: ${mediaConflict}`);
    mark("ipc04-B-checked.json", { liveTaskCount: livePage.total, message: mediaConflict });
    await waitForMarker("ipc04-A-released.json");
    const snapshotAfterMedia = await invoke("get_taobao_review_snapshot", { itemInput: fixture.itemInput });
    assert.equal(snapshotAfterMedia.storedCount, 1);
    assert.equal(snapshotAfterMedia.history.length, 1);
    assert.equal(snapshotAfterMedia.media.length, 1);
    mark("ipc04-B-verified.json", { storedCount: snapshotAfterMedia.storedCount, historyCount: snapshotAfterMedia.history.length, mediaCount: snapshotAfterMedia.media.length });
    await waitForMarker("ipc05-A-held.json");
    const before = await invoke("get_local_data_status");
    assert.equal(before.workspaceDir, fixture.initialWorkspaceDir);
    const conflict = await expectInvokeFailure("set_workspace_directory", { selectedPath: customWorkspaceDir });
    assert.ok(conflict.includes("另一个应用进程正在处理媒体或素材目录"), `unexpected workspace conflict: ${conflict}`);
    const after = await invoke("get_local_data_status");
    assert.equal(after.workspaceDir, fixture.initialWorkspaceDir, "failed workspace change must not persist");
    mark("ipc05-B-checked.json", { workspaceDir: after.workspaceDir, message: conflict });
    await waitForMarker("ipc05-A-released.json");
    mark("ipc05-B-verified.json", { workspaceUnchanged: true });

    mark("ipc07-B-ready.json");
    await waitForMarker("ipc07-A-ready.json");
    for (let iteration = 0; iteration < 10; iteration += 1) assertLiveTaskPage(await listTasks(fixture), fixture);
    const relativePath = `g72b-${instance}.txt`;
    const content = `G7.2-B IPC-07 ${instance} ${fixture.itemId}` + String.fromCharCode(10);
    const savedPath = await writeWorkspaceWithRetry(relativePath, content);
    assert.equal(readFileSync(savedPath, "utf8"), content);
    mark("ipc07-B-write-done.json", { savedPath, content });
    await waitForMarker("ipc07-A-write-done.json");
    const report = await invoke("wdio_test_database_report");
    assert.equal(report.integrityCheck, "ok");
    assert.equal(report.foreignKeyViolations, 0);
    assert.equal(report.reviewCount, 1);
    assert.equal(report.queryCount, 1);
    assert.equal(report.mediaCount, 1);
    mark("ipc07-B-passed.json", report);
    await waitForMarker("ipc07-A-passed.json");

    await waitForMarker("ipc06-A-held.json");
    const busy = await expectInvokeFailure("wdio_test_acquire_permit", { domain: "media-mutation" });
    assert.ok(busy.includes("另一个应用进程正在处理媒体"), `expected busy lock before owner exit, got: ${busy}`);
    mark("ipc06-B-busy-confirmed.json", { message: busy });
    await waitForMarker("ipc06-kill-now.json", 120000);
    await waitForMarker("ipc06-process-killed.json", 30000);
    let acquired = false;
    let lastError = "";
    for (let attempt = 0; attempt < 40; attempt += 1) {
      try {
        await invoke("wdio_test_acquire_permit", { domain: "media-mutation" });
        acquired = true;
        break;
      } catch (error) {
        lastError = errorMessage(error);
        if (!lastError.includes("另一个应用进程正在处理媒体")) throw error;
        await delay(150);
      }
    }
    assert.ok(acquired, `survivor failed to acquire the released OS lock: ${lastError}`);
    const survivor = await invoke("wdio_test_runtime_info");
    const lockFile = join(survivor.appDataDir, "database", ".taobao-media-mutation.lock");
    assert.ok(existsSync(lockFile), "stable lock file must remain on disk after process death");
    await invoke("wdio_test_release_permit", { domain: "media-mutation" });
    mark("ipc06-B-recovered.json", { survivorPid: survivor.pid, lockFileExists: true, acquiredAfterOwnerExit: true });
  });
});
