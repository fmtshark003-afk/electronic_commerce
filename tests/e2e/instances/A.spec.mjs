import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const instance = "A";
const barrierDir = process.env.ELECTRONIC_COMMERCE_WDIO_BARRIER_DIR;
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitForPeer(path, description) {
  const deadline = Date.now() + 90000;
  while (!existsSync(path)) {
    if (Date.now() >= deadline) throw new Error(`Timed out waiting for ${description}`);
    await delay(100);
  }
}

describe("G7.2 native Tauri dual-instance IPC — instance A", () => {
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
    const ownFile = join(barrierDir, "instance-A.json");
    const peerFile = join(barrierDir, "instance-B.json");
    writeFileSync(ownFile, JSON.stringify(result, null, 2), { flag: "wx" });
    await waitForPeer(peerFile, "instance B startup IPC");

    const peer = JSON.parse(readFileSync(peerFile, "utf8"));
    assert.notEqual(result.pid, peer.pid, "the two Tauri applications must be distinct OS processes");
    assert.notEqual(result.webdriverPort, peer.webdriverPort, "each embedded WebDriver server must use a distinct port");
    assert.equal(result.appDataDir, peer.appDataDir, "both processes must use the same isolated app-data directory");
    assert.equal(result.schemaVersion, peer.schemaVersion);

    const readyFile = join(barrierDir, "ipc-02-A-ready");
    const peerReadyFile = join(barrierDir, "ipc-02-B-ready");
    writeFileSync(readyFile, "ready", { flag: "wx" });
    await waitForPeer(peerReadyFile, "instance B IPC-02 barrier");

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
    const baseline = JSON.stringify(pages[0]);
    assert.ok(pages.every((page) => JSON.stringify(page) === baseline), "read-only concurrent pages must be stable");
    writeFileSync(join(barrierDir, "ipc-02-A-result.json"), JSON.stringify({ count: pages.length, total: pages[0].total }));

    await browser.tauri.execute(({ core }) => core.invoke("wdio_hold_top_query_lock"));
    writeFileSync(join(barrierDir, "ipc-03-A-held"), "held", { flag: "wx" });
    await waitForPeer(join(barrierDir, "ipc-03-B-result.json"), "IPC-03 lock contention result");
    await browser.tauri.execute(({ core }) => core.invoke("wdio_release_top_query_lock"));

    await browser.tauri.execute(({ core }) => core.invoke("wdio_hold_media_mutation_lock"));
    writeFileSync(join(barrierDir, "ipc-04-A-held"), "held", { flag: "wx" });
    await waitForPeer(join(barrierDir, "ipc-04-B-result.json"), "IPC-04 media lock contention result");
    await browser.tauri.execute(({ core }) => core.invoke("wdio_release_media_mutation_lock"));
  });
});
