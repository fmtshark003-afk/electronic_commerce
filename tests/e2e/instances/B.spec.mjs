import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const instance = "B";
const barrierDir = process.env.ELECTRONIC_COMMERCE_WDIO_BARRIER_DIR;
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitForPeer(path, description) {
  const deadline = Date.now() + 90000;
  while (!existsSync(path)) {
    if (Date.now() >= deadline) throw new Error(`Timed out waiting for ${description}`);
    await delay(100);
  }
}

describe("G7.2 native Tauri dual-instance IPC — instance B", () => {
  it("proves real IPC startup and concurrent task-list reads", async () => {
    assert.ok(barrierDir, "barrier directory must be supplied by the parent runner");
    mkdirSync(barrierDir, { recursive: true });

    const status = await browser.tauri.execute(({ core }) => core.invoke("get_local_data_status"));
    const runtime = await browser.tauri.execute(({ core }) => core.invoke("wdio_test_runtime_info"));
    assert.equal(status.databaseReady, true);
    assert.ok(status.schemaVersion >= 7);
    assert.equal(status.appDataDir, runtime.appDataDir);
    assert.equal(runtime.webdriverPort, process.env.TAURI_WEBDRIVER_PORT);
    assert.ok(Number.isInteger(runtime.pid) && runtime.pid > 0);

    const result = {
      instance,
      pid: runtime.pid,
      appDataDir: runtime.appDataDir,
      schemaVersion: runtime.schemaVersion,
      webdriverPort: runtime.webdriverPort,
      databaseReady: status.databaseReady
    };
    const ownFile = join(barrierDir, "instance-B.json");
    const peerFile = join(barrierDir, "instance-A.json");
    writeFileSync(ownFile, JSON.stringify(result, null, 2), { flag: "wx" });
    await waitForPeer(peerFile, "instance A startup IPC");
    await waitForPeer(join(barrierDir, "ipc-01-fixtures-ready"), "synthetic collection-task fixture setup");
    const fixtureSetup = JSON.parse(readFileSync(join(barrierDir, "ipc-01-fixtures-ready"), "utf8"));
    assert.equal(fixtureSetup.seededCount, 2);

    const peer = JSON.parse(readFileSync(peerFile, "utf8"));
    assert.notEqual(result.pid, peer.pid, "the two Tauri applications must be distinct OS processes");
    assert.notEqual(result.webdriverPort, peer.webdriverPort, "each embedded WebDriver server must use a distinct port");
    assert.equal(result.appDataDir, peer.appDataDir, "both processes must use the same isolated app-data directory");
    assert.equal(result.schemaVersion, peer.schemaVersion);

    const readyFile = join(barrierDir, "ipc-02-B-ready");
    const peerReadyFile = join(barrierDir, "ipc-02-A-ready");
    writeFileSync(readyFile, "ready", { flag: "wx" });
    await waitForPeer(peerReadyFile, "instance A IPC-02 barrier");

    const pages = await Promise.all(Array.from({ length: 24 }, () =>
      browser.tauri.execute(({ core }) => core.invoke("list_collection_tasks", {
        statusFilter: "all",
        limit: 25,
        offset: 0
      }))
    ));
    assert.equal(pages.length, 24);
    for (const page of pages) {
      assert.ok(Array.isArray(page.tasks), "task page must contain a tasks array");
      assert.ok(Number.isInteger(page.total) && page.total >= 0, "total must be a non-negative integer");
      assert.equal(page.limit, 25);
      assert.equal(page.offset, 0);
      for (const task of page.tasks) {
        assert.equal(typeof task.id, "string");
        assert.equal(typeof task.status, "string");
        assert.equal(typeof task.platform, "string");
      }
    }
    assert.equal(pages[0].total, 2, "both synthetic tasks must be visible through real IPC");
    assert.equal(pages[0].tasks.length, 2);
    assert.deepEqual(
      pages[0].tasks.map((task) => task.productId).sort(),
      ["990000000001", "990000000002"]
    );
    for (const task of pages[0].tasks) {
      assert.equal(task.taskType, "review_query");
      assert.equal(task.status, "success");
      assert.equal(task.state, "completed");
      assert.equal(task.platform, "taobao");
    }
    const baseline = JSON.stringify(pages[0]);
    assert.ok(pages.every((page) => JSON.stringify(page) === baseline), "read-only concurrent pages must be stable");
    writeFileSync(
      join(barrierDir, "ipc-02-B-result.json"),
      JSON.stringify({ count: pages.length, total: pages[0].total, fixtureProductIds: pages[0].tasks.map((task) => task.productId).sort() })
    );

    await waitForPeer(join(barrierDir, "ipc-03-A-held"), "instance A TOP-query lock");
    let topDeleteError = "";
    try {
      await browser.tauri.execute(({ core }) => core.invoke("delete_taobao_review_history", {
        itemInput: "https://item.taobao.com/item.htm?id=123456789"
      }));
    } catch (error) {
      topDeleteError = String(error);
    }
    assert.ok(topDeleteError.includes("另一个应用进程正在查询或清除淘宝评价数据"), `expected TOP lock conflict, got: ${topDeleteError}`);
    writeFileSync(join(barrierDir, "ipc-03-B-result.json"), JSON.stringify({ rejected: true, message: topDeleteError }));

    await waitForPeer(join(barrierDir, "ipc-04-A-held"), "instance A media-mutation lock");
    const readDuringMediaLock = await browser.tauri.execute(({ core }) => core.invoke("list_collection_tasks", {
      statusFilter: "all",
      limit: 25,
      offset: 0
    }));
    assert.ok(Array.isArray(readDuringMediaLock.tasks), "read-only task listing must remain available during media mutation");
    assert.equal(readDuringMediaLock.total, 2, "read-only listing must retain both synthetic tasks during media mutation");
    assert.equal(readDuringMediaLock.tasks.length, 2);
    let mediaDeleteError = "";
    try {
      await browser.tauri.execute(({ core }) => core.invoke("delete_taobao_review_history", {
        itemInput: "https://item.taobao.com/item.htm?id=123456789"
      }));
    } catch (error) {
      mediaDeleteError = String(error);
    }
    assert.ok(mediaDeleteError.includes("另一个应用进程正在处理媒体或素材目录"), `expected media lock conflict for history deletion, got: ${mediaDeleteError}`);

    const workspacePath = process.env.ELECTRONIC_COMMERCE_WDIO_APP_DATA_DIR;
    assert.ok(workspacePath, "isolated WDIO app-data directory must be supplied by the parent runner");
    let workspaceError = "";
    try {
      await browser.tauri.execute(
        ({ core }, selectedPath) => core.invoke("set_workspace_directory", { selectedPath }),
        workspacePath
      );
    } catch (error) {
      workspaceError = String(error);
    }
    assert.ok(workspaceError.includes("另一个应用进程正在处理媒体或素材目录"), `expected media lock conflict for workspace mutation, got: ${workspaceError}`);
    writeFileSync(join(barrierDir, "ipc-04-B-result.json"), JSON.stringify({
      readSucceeded: true,
      deleteRejected: true,
      workspaceRejected: true,
      deleteMessage: mediaDeleteError,
      workspaceMessage: workspaceError
    }));

    await waitForPeer(join(barrierDir, "ipc-05-A-result.json"), "instance A workspace switch result");
    const expectedWorkspace = JSON.parse(readFileSync(join(barrierDir, "ipc-05-A-result.json"), "utf8"));
    const persistedWorkspace = await browser.tauri.execute(({ core }) => core.invoke("get_local_data_status"));
    assert.equal(persistedWorkspace.workspaceCustom, true);
    assert.equal(persistedWorkspace.workspaceDir, expectedWorkspace.workspaceDir, "workspace setting must be visible across processes");
    assert.equal(persistedWorkspace.schemaVersion, expectedWorkspace.schemaVersion);
    writeFileSync(
      join(barrierDir, "ipc-05-B-result.json"),
      JSON.stringify({
        workspaceDir: persistedWorkspace.workspaceDir,
        workspaceCustom: persistedWorkspace.workspaceCustom,
        schemaVersion: persistedWorkspace.schemaVersion
      }),
      { flag: "wx" }
    );

    await waitForPeer(join(barrierDir, "ipc-07-A-result.json"), "instance A database integrity result");
    const expectedIntegrity = JSON.parse(readFileSync(join(barrierDir, "ipc-07-A-result.json"), "utf8"));
    const integrity = await browser.tauri.execute(({ core }) => core.invoke("wdio_database_integrity_check"));
    assert.equal(integrity.integrityCheck, "ok");
    assert.equal(integrity.foreignKeyViolations, 0);
    assert.equal(integrity.schemaVersion, expectedIntegrity.schemaVersion);
    writeFileSync(
      join(barrierDir, "ipc-07-B-result.json"),
      JSON.stringify(integrity),
      { flag: "wx" }
    );

    await waitForPeer(join(barrierDir, "ipc-08-A-result.json"), "instance A workspace reset result");
    const expectedReset = JSON.parse(readFileSync(join(barrierDir, "ipc-08-A-result.json"), "utf8"));
    const persistedReset = await browser.tauri.execute(({ core }) => core.invoke("get_local_data_status"));
    assert.equal(persistedReset.workspaceCustom, false);
    assert.equal(persistedReset.workspaceDir, expectedReset.workspaceDir, "workspace reset must be visible across processes");
    assert.equal(persistedReset.schemaVersion, expectedReset.schemaVersion);
    writeFileSync(
      join(barrierDir, "ipc-08-B-result.json"),
      JSON.stringify({
        workspaceDir: persistedReset.workspaceDir,
        workspaceCustom: persistedReset.workspaceCustom,
        schemaVersion: persistedReset.schemaVersion
      }),
      { flag: "wx" }
    );

    await waitForPeer(join(barrierDir, "ipc-06-A-held.json"), "instance A holds the TOP-query OS lock");
    let lockBeforeTerminationError = "";
    try {
      await browser.tauri.execute(({ core }) => core.invoke("wdio_hold_top_query_lock"));
    } catch (error) {
      lockBeforeTerminationError = String(error);
    }
    assert.ok(
      lockBeforeTerminationError.includes("另一个应用进程正在查询或清除淘宝评价数据"),
      `expected the live Tauri process to hold the TOP-query OS lock, got: ${lockBeforeTerminationError}`
    );
    writeFileSync(
      join(barrierDir, "ipc-06-B-before.json"),
      JSON.stringify({ rejected: true, message: lockBeforeTerminationError }),
      { flag: "wx" }
    );

    await waitForPeer(join(barrierDir, "ipc-06-A-terminated"), "runner confirmation that instance A exited");
    await browser.tauri.execute(({ core }) => core.invoke("wdio_hold_top_query_lock"));
    await browser.tauri.execute(({ core }) => core.invoke("wdio_release_top_query_lock"));
    writeFileSync(
      join(barrierDir, "ipc-06-B-after.json"),
      JSON.stringify({ acquired: true, released: true, pid: runtime.pid }),
      { flag: "wx" }
    );
  });
});
