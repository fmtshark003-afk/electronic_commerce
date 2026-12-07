import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import {
  copyFileSync,
  createWriteStream,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";

const repoRoot = process.cwd();
const artifactRoot = resolve(repoRoot, "src-tauri/target/wdio-artifacts");
const appBinary = resolve(
  process.env.WDIO_APP_BINARY ||
    join(
      repoRoot,
      "src-tauri/target/release",
      process.platform === "win32"
        ? "electronic-commerce-workbench.exe"
        : "electronic-commerce-workbench"
    )
);
const npmCommand = process.platform === "win32" ? "npm.cmd" : "npm";

assert.ok(existsSync(appBinary), "WDIO test binary not found: " + appBinary);

const tempRoot = mkdtempSync(join(tmpdir(), "electronic-commerce-wdio-"));
const appDataDir = join(tempRoot, "app-data");
const barrierDir = join(tempRoot, "barrier");
const sharedWorkspaceDir = join(tempRoot, "shared-workspace");
const logsDir = join(artifactRoot, "logs");
mkdirSync(appDataDir, { recursive: true });
mkdirSync(barrierDir, { recursive: true });
mkdirSync(sharedWorkspaceDir, { recursive: true });
mkdirSync(logsDir, { recursive: true });
writeFileSync(join(tempRoot, ".wdio-test-root"), "electronic-commerce-wdio-test-root-v1\n", { flag: "wx" });

const childProcesses = [];
const childByInstance = new Map();
const runOne = (instance, port) =>
  new Promise((resolveRun, rejectRun) => {
    const logPath = join(logsDir, "instance-" + instance + ".log");
    const logStream = createWriteStream(logPath);
    const env = {
      ...process.env,
      WDIO_INSTANCE_ID: instance,
      WDIO_APP_BINARY: appBinary,
      TAURI_WEBDRIVER_PORT: String(port),
      ELECTRONIC_COMMERCE_WDIO_APP_DATA_DIR: appDataDir,
      ELECTRONIC_COMMERCE_WDIO_SHARED_WORKSPACE_DIR: sharedWorkspaceDir,
      ELECTRONIC_COMMERCE_WDIO_RUN_ROOT: tempRoot,
      ELECTRONIC_COMMERCE_WDIO_BARRIER_DIR: barrierDir
    };
    const child = spawn(
      npmCommand,
      ["exec", "--", "wdio", "run", "tests/e2e/wdio.conf.mjs"],
      {
        cwd: repoRoot,
        env,
        shell: process.platform === "win32",
        detached: process.platform !== "win32",
        windowsHide: true,
        stdio: ["ignore", "pipe", "pipe"]
      }
    );
    childProcesses.push(child);
    childByInstance.set(instance, child);
    child.stdout.pipe(logStream);
    child.stderr.pipe(logStream);
    child.once("error", (error) => {
      logStream.end();
      rejectRun(error);
    });
    child.once("close", (code, signal) => {
      logStream.end();
      resolveRun({ instance, code, signal, logPath });
    });
  });

const delay = (ms) => new Promise((resolveDelay) => setTimeout(resolveDelay, ms));

async function waitForFile(path, description, timeoutMs = 90000) {
  const deadline = Date.now() + timeoutMs;
  while (!existsSync(path)) {
    if (Date.now() >= deadline) throw new Error("Timed out waiting for " + description + ": " + path);
    await delay(100);
  }
}

function isProcessAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    if (error && error.code === "EPERM") return true;
    if (error && error.code === "ESRCH") return false;
    throw error;
  }
}

function terminateApplicationProcess(pid) {
  if (!Number.isInteger(pid) || pid <= 0) throw new Error("Invalid Tauri application PID: " + pid);
  if (process.platform === "win32") {
    const result = spawnSync("taskkill", ["/PID", String(pid), "/T", "/F"], {
      encoding: "utf8",
      windowsHide: true
    });
    if (result.status !== 0 && isProcessAlive(pid)) {
      throw new Error("taskkill failed for Tauri PID " + pid + ": " + (result.stderr || result.stdout));
    }
    return;
  }
  try {
    process.kill(pid, "SIGKILL");
  } catch (error) {
    if (!error || error.code !== "ESRCH") throw error;
  }
}

function terminateChild(child) {
  if (!child || !child.pid || child.exitCode !== null || child.signalCode !== null) return;
  if (process.platform === "win32") {
    spawn("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true });
  } else {
    try {
      process.kill(-child.pid, "SIGTERM");
    } catch {
      child.kill("SIGTERM");
    }
  }
}

async function waitForPidExit(pid, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (isProcessAlive(pid)) {
    if (Date.now() >= deadline) throw new Error("Tauri process did not exit after forced termination: " + pid);
    await delay(100);
  }
}

async function waitForChildExit(child, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (child && child.exitCode === null && child.signalCode === null) {
    if (Date.now() >= deadline) throw new Error("WDIO runner did not exit after process-termination test");
    await delay(100);
  }
}

async function terminateChildAndWait(child) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  terminateChild(child);
  try {
    await waitForChildExit(child, 8000);
  } catch {
    if (process.platform === "win32") {
      spawnSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], {
        encoding: "utf8",
        windowsHide: true
      });
    } else {
      try {
        process.kill(-child.pid, "SIGKILL");
      } catch {
        child.kill("SIGKILL");
      }
    }
    await waitForChildExit(child, 8000);
  }
}

let timedOut = false;
const timeout = setTimeout(() => {
  timedOut = true;
  for (const child of childProcesses) terminateChild(child);
}, 210000);

let outcomes = [];
let failure = null;
let forcedTerminationEvidence = null;
try {
  const outcomesPromise = Promise.all([runOne("A", 4445), runOne("B", 4446)])
    .then((value) => ({ outcomes: value }))
    .catch((error) => ({ error }));

  await waitForFile(join(barrierDir, "ipc-06-A-held.json"), "instance A holding the TOP-query OS lock", 120000);
  const held = JSON.parse(readFileSync(join(barrierDir, "ipc-06-A-held.json"), "utf8"));
  const a = JSON.parse(readFileSync(join(barrierDir, "instance-A.json"), "utf8"));
  const b = JSON.parse(readFileSync(join(barrierDir, "instance-B.json"), "utf8"));
  assert.equal(held.pid, a.pid, "the held lock must belong to the recorded Tauri A process");
  assert.notEqual(held.pid, b.pid, "the lock owner must be a distinct process from instance B");
  assert.equal(held.lockDomain, "review-query");
  assert.ok(isProcessAlive(held.pid), "instance A must still be alive while it holds the lock");

  await waitForFile(join(barrierDir, "ipc-06-B-before.json"), "instance B rejecting the lock while A is alive", 30000);
  const before = JSON.parse(readFileSync(join(barrierDir, "ipc-06-B-before.json"), "utf8"));
  assert.equal(before.rejected, true);
  assert.ok(
    String(before.message).includes("另一个应用进程正在查询或清除淘宝评价数据"),
    "instance B must observe the production TOP-query lock conflict before A exits"
  );

  const aRunner = childByInstance.get("A");
  assert.ok(aRunner && aRunner.exitCode === null && aRunner.signalCode === null, "instance A WDIO runner must still be active before forced termination");
  terminateApplicationProcess(held.pid);
  await terminateChildAndWait(aRunner);
  await waitForPidExit(held.pid);
  forcedTerminationEvidence = {
    pid: held.pid,
    lockDomain: held.lockDomain,
    platform: process.platform,
    killedBy: process.platform === "win32" ? "taskkill /T /F" : "SIGKILL",
    processExited: true,
    bRejectedBeforeExit: true
  };
  writeFileSync(
    join(barrierDir, "ipc-06-A-terminated"),
    JSON.stringify(forcedTerminationEvidence),
    { flag: "wx" }
  );

  const settled = await outcomesPromise;
  if (settled.error) throw settled.error;
  outcomes = settled.outcomes;
  if (timedOut) throw new Error("Dual-instance WDIO run exceeded 210 seconds");

  const outcomeA = outcomes.find((outcome) => outcome.instance === "A");
  const outcomeB = outcomes.find((outcome) => outcome.instance === "B");
  assert.ok(outcomeA, "instance A WDIO outcome must be recorded");
  assert.ok(outcomeB, "instance B WDIO outcome must be recorded");
  assert.equal(outcomeB.code, 0, "instance B must complete all IPC assertions after A is killed");
  assert.ok(forcedTerminationEvidence.processExited, "instance A process termination must be confirmed");

  const finalA = JSON.parse(readFileSync(join(barrierDir, "instance-A.json"), "utf8"));
  const finalB = JSON.parse(readFileSync(join(barrierDir, "instance-B.json"), "utf8"));
  assert.notEqual(finalA.pid, finalB.pid);
  assert.notEqual(finalA.webdriverPort, finalB.webdriverPort);
  assert.equal(finalA.appDataDir, finalB.appDataDir);
  assert.equal(finalA.schemaVersion, finalB.schemaVersion);

  const ipc02A = JSON.parse(readFileSync(join(barrierDir, "ipc-02-A-result.json"), "utf8"));
  const ipc02B = JSON.parse(readFileSync(join(barrierDir, "ipc-02-B-result.json"), "utf8"));
  assert.equal(ipc02A.count, 24);
  assert.equal(ipc02B.count, 24);
  assert.equal(ipc02A.total, 2);
  assert.equal(ipc02B.total, 2);
  assert.deepEqual(ipc02A.fixtureProductIds, ["990000000001", "990000000002"]);
  assert.deepEqual(ipc02B.fixtureProductIds, ["990000000001", "990000000002"]);

  const ipc03B = JSON.parse(readFileSync(join(barrierDir, "ipc-03-B-result.json"), "utf8"));
  const ipc04B = JSON.parse(readFileSync(join(barrierDir, "ipc-04-B-result.json"), "utf8"));
  assert.equal(ipc03B.rejected, true);
  assert.ok(String(ipc03B.message).includes("另一个应用进程正在查询或清除淘宝评价数据"));
  assert.equal(ipc04B.readSucceeded, true);
  assert.equal(ipc04B.deleteRejected, true);
  assert.equal(ipc04B.workspaceRejected, true);

  const ipc05A = JSON.parse(readFileSync(join(barrierDir, "ipc-05-A-result.json"), "utf8"));
  const ipc05B = JSON.parse(readFileSync(join(barrierDir, "ipc-05-B-result.json"), "utf8"));
  const ipc07A = JSON.parse(readFileSync(join(barrierDir, "ipc-07-A-result.json"), "utf8"));
  const ipc07B = JSON.parse(readFileSync(join(barrierDir, "ipc-07-B-result.json"), "utf8"));
  const ipc08A = JSON.parse(readFileSync(join(barrierDir, "ipc-08-A-result.json"), "utf8"));
  const ipc08B = JSON.parse(readFileSync(join(barrierDir, "ipc-08-B-result.json"), "utf8"));
  const ipc06Before = JSON.parse(readFileSync(join(barrierDir, "ipc-06-B-before.json"), "utf8"));
  const ipc06After = JSON.parse(readFileSync(join(barrierDir, "ipc-06-B-after.json"), "utf8"));

  assert.equal(ipc05A.workspaceCustom, true);
  assert.equal(ipc05B.workspaceDir, ipc05A.workspaceDir);
  assert.equal(ipc08A.workspaceCustom, false);
  assert.equal(ipc08B.workspaceDir, ipc08A.workspaceDir);
  assert.equal(ipc06Before.rejected, true);
  assert.equal(ipc06After.acquired, true);
  assert.equal(ipc06After.released, true);
  assert.equal(ipc06After.pid, finalB.pid);
  for (const integrity of [ipc07A, ipc07B]) {
    assert.equal(integrity.integrityCheck, "ok");
    assert.equal(integrity.foreignKeyViolations, 0);
    assert.equal(integrity.schemaVersion, 7);
  }

  writeFileSync(
    join(artifactRoot, "dual-instance-results.json"),
    JSON.stringify(
      {
        passed: true,
        appBinary,
        instances: [finalA, finalB],
        ipcStages: {
          ipc01SyntheticFixturesSeeded: true,
          ipc02TwentyFourConcurrentReadsPerInstance: true,
          ipc03TopQueryLockContention: true,
          ipc04MediaMutationLockContentionAndReadAvailability: true,
          ipc05WorkspaceWriteVisibleAcrossProcesses: true,
          ipc06ForceTerminatingLockOwnerReleasesOsLock: true,
          ipc07DatabaseIntegrityOnBothInstances: true,
          ipc08WorkspaceResetVisibleAcrossProcesses: true
        },
        forcedTerminationEvidence,
        outcomes
      },
      null,
      2
    )
  );
} catch (error) {
  failure = error;
  for (const child of childProcesses) terminateChild(child);
  const results = {};
  for (const instance of ["A", "B"]) {
    const resultPath = join(barrierDir, "instance-" + instance + ".json");
    if (existsSync(resultPath)) results[instance] = JSON.parse(readFileSync(resultPath, "utf8"));
  }
  const partialIpcStages = {};
  for (const stage of [
    "ipc-01-fixtures-ready",
    "ipc-02-A-result.json",
    "ipc-02-B-result.json",
    "ipc-03-A-held",
    "ipc-03-B-result.json",
    "ipc-04-A-held",
    "ipc-04-B-result.json",
    "ipc-05-A-result.json",
    "ipc-05-B-result.json",
    "ipc-06-A-held.json",
    "ipc-06-B-before.json",
    "ipc-06-A-terminated",
    "ipc-06-B-after.json",
    "ipc-07-A-result.json",
    "ipc-07-B-result.json",
    "ipc-08-A-result.json",
    "ipc-08-B-result.json"
  ]) {
    const stagePath = join(barrierDir, stage);
    if (existsSync(stagePath)) {
      partialIpcStages[stage] = stage.endsWith(".json")
        ? JSON.parse(readFileSync(stagePath, "utf8"))
        : "present";
    }
  }
  writeFileSync(
    join(artifactRoot, "dual-instance-results.json"),
    JSON.stringify(
      {
        passed: false,
        timedOut,
        error: String(error && error.stack ? error.stack : error),
        appBinary,
        tempRoot,
        outcomes,
        forcedTerminationEvidence,
        partialInstances: results,
        partialIpcStages
      },
      null,
      2
    )
  );
} finally {
  clearTimeout(timeout);
  const databaseDir = join(appDataDir, "database");
  if (existsSync(databaseDir)) {
    mkdirSync(join(artifactRoot, "app-data"), { recursive: true });
    for (const file of ["workbench.sqlite", "workbench.sqlite-shm", "workbench.sqlite-wal"]) {
      const source = join(databaseDir, file);
      if (existsSync(source)) copyFileSync(source, join(artifactRoot, "app-data", file));
    }
  }
  if (!failure) {
    const resolvedTemp = resolve(tempRoot);
    const allowedRoot = resolve(tmpdir());
    if (
      dirname(resolvedTemp) === allowedRoot &&
      resolvedTemp.split(/[\\/]/).at(-1).startsWith("electronic-commerce-wdio-")
    ) {
      rmSync(resolvedTemp, { recursive: true, force: true });
    }
  }
}

if (failure) {
  console.error(failure);
  console.error("WDIO temporary data preserved at: " + tempRoot);
  process.exitCode = 1;
} else {
  console.log("G7.2 real dual-instance IPC smoke passed, including process-exit lock recovery.");
}
