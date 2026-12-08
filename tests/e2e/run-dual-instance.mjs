import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import {
  copyFileSync,
  createWriteStream,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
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
assert.ok(existsSync(appBinary), `WDIO test binary not found: ${appBinary}`);

const tempRoot = mkdtempSync(join(tmpdir(), "electronic-commerce-wdio-"));
const appDataDir = join(tempRoot, "app-data");
const barrierDir = join(tempRoot, "barrier");
const customWorkspaceDir = join(tempRoot, "custom-workspace");
const logsDir = join(artifactRoot, "logs");
mkdirSync(appDataDir, { recursive: true });
mkdirSync(barrierDir, { recursive: true });
mkdirSync(customWorkspaceDir, { recursive: true });
mkdirSync(logsDir, { recursive: true });
writeFileSync(
  join(tempRoot, ".wdio-test-root"),
  "electronic-commerce-wdio-test-root-v1" + String.fromCharCode(10),
  { flag: "wx" }
);

const childProcesses = [];
const childByInstance = new Map();
const delay = (milliseconds) => new Promise((resolveDelay) => setTimeout(resolveDelay, milliseconds));

const runOne = (instance, port) =>
  new Promise((resolveRun, rejectRun) => {
    const logPath = join(logsDir, `instance-${instance}.log`);
    const logStream = createWriteStream(logPath);
    const env = {
      ...process.env,
      WDIO_INSTANCE_ID: instance,
      WDIO_APP_BINARY: appBinary,
      TAURI_WEBDRIVER_PORT: String(port),
      ELECTRONIC_COMMERCE_WDIO_APP_DATA_DIR: appDataDir,
      ELECTRONIC_COMMERCE_WDIO_RUN_ROOT: tempRoot,
      ELECTRONIC_COMMERCE_WDIO_BARRIER_DIR: barrierDir,
      ELECTRONIC_COMMERCE_WDIO_CUSTOM_WORKSPACE_DIR: customWorkspaceDir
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
      child.spawnError = error;
      logStream.end();
      resolveRun({ instance, code: null, signal: null, error: String(error), logPath });
    });
    child.once("close", (code, signal) => {
      logStream.end();
      resolveRun({ instance, code, signal, logPath });
    });
  });

function terminateChild(child) {
  if (!child?.pid || child.exitCode !== null || child.signalCode !== null) return;
  if (process.platform === "win32") {
    spawn("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore" });
  } else {
    try {
      process.kill(-child.pid, "SIGTERM");
    } catch {
      child.kill("SIGTERM");
    }
  }
}

function isPidAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error?.code === "EPERM";
  }
}

function forceKillTauriProcess(pid) {
  if (process.platform === "win32") {
    // Terminate only the Tauri owner process. /T also kills its WebView2
    // descendants, which may include a browser process shared with the
    // surviving second Tauri instance and invalidate its live WebDriver IPC.
    const result = spawnSync("taskkill", ["/PID", String(pid), "/F"], { encoding: "utf8" });
    if (result.status !== 0 && isPidAlive(pid)) {
      throw new Error(`taskkill failed for Tauri PID ${pid}: ${result.stdout} ${result.stderr}`);
    }
  } else {
    process.kill(pid, "SIGKILL");
  }
}

async function waitForPidExit(pid, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  while (isPidAlive(pid)) {
    if (Date.now() >= deadline) throw new Error(`Tauri PID ${pid} remained alive after force termination`);
    await delay(100);
  }
}

async function waitForMarkerWithChild(markerName, child, timeoutMs = 240000) {
  const markerPath = join(barrierDir, markerName);
  const deadline = Date.now() + timeoutMs;
  while (!existsSync(markerPath)) {
    if (child?.spawnError) {
      throw new Error(`WDIO instance could not start before marker ${markerName}: ${child.spawnError}`);
    }
    if (child && (child.exitCode !== null || child.signalCode !== null)) {
      throw new Error(`WDIO instance exited before marker ${markerName}: code=${child.exitCode}, signal=${child.signalCode}`);
    }
    if (Date.now() >= deadline) throw new Error(`Timed out waiting for marker ${markerName}`);
    await delay(100);
  }
  return JSON.parse(readFileSync(markerPath, "utf8"));
}

function writeParentMarker(name, payload) {
  writeFileSync(join(barrierDir, name), JSON.stringify(payload, null, 2), { flag: "wx" });
}
function readMarker(name) {
  return JSON.parse(readFileSync(join(barrierDir, name), "utf8"));
}

let timedOut = false;
const timeout = setTimeout(() => {
  timedOut = true;
  for (const child of childProcesses) terminateChild(child);
}, 360000);

let outcomes = [];
let failure = null;
let forcedTermination = null;
try {
  const runA = runOne("A", 4445);
  const runB = runOne("B", 4446);
  const owner = await waitForMarkerWithChild("ipc06-A-held.json", childByInstance.get("A"));
  const busy = await waitForMarkerWithChild("ipc06-B-busy-confirmed.json", childByInstance.get("B"));
  assert.ok(Number.isInteger(owner.pid) && owner.pid > 0);
  assert.notEqual(owner.pid, process.pid, "runner must not kill itself");
  assert.notEqual(owner.pid, childByInstance.get("A").pid, "kill target must be the Tauri process, not WDIO");
  const instanceA = readMarker("instance-A.json");
  const instanceB = readMarker("instance-B.json");
  assert.equal(owner.pid, instanceA.pid);
  assert.equal(owner.appDataDir, instanceA.appDataDir);
  assert.notEqual(instanceA.pid, instanceB.pid);

  writeParentMarker("ipc06-kill-now.json", {
    ownerPid: owner.pid,
    method: process.platform === "win32" ? "taskkill /F (owner process only)" : "SIGKILL"
  });
  forceKillTauriProcess(owner.pid);
  await waitForPidExit(owner.pid);
  forcedTermination = {
    ownerPid: owner.pid,
    method: process.platform === "win32" ? "taskkill /F (owner process only)" : "SIGKILL",
    processExited: true,
    busyConflictObservedBeforeKill: Boolean(busy.message)
  };
  writeParentMarker("ipc06-process-killed.json", forcedTermination);
  terminateChild(childByInstance.get("A"));

  const recovery = await waitForMarkerWithChild(
    "ipc06-B-recovered.json",
    childByInstance.get("B"),
    90000
  );
  outcomes = await Promise.all([runA, runB]);
  const outcomeA = outcomes.find((outcome) => outcome.instance === "A");
  const outcomeB = outcomes.find((outcome) => outcome.instance === "B");
  assert.ok(outcomeA && (outcomeA.signal !== null || outcomeA.code !== 0));
  assert.equal(outcomeB?.code, 0, "surviving Tauri instance must complete all remaining IPC checks");
  assert.equal(timedOut, false);

  const a = readMarker("instance-A.json");
  const b = readMarker("instance-B.json");
  assert.notEqual(a.pid, b.pid);
  assert.notEqual(a.webdriverPort, b.webdriverPort);
  assert.equal(a.appDataDir, b.appDataDir);
  assert.equal(a.schemaVersion, b.schemaVersion);

  const requiredMarkers = [
    "ipc02-A-passed.json", "ipc02-B-passed.json",
    "ipc03-A-passed.json", "ipc03-B-verified.json",
    "ipc04-A-passed.json", "ipc04-B-verified.json",
    "ipc05-A-passed.json", "ipc05-B-verified.json",
    "ipc07-A-passed.json", "ipc07-B-passed.json",
    "ipc06-B-recovered.json"
  ];
  for (const marker of requiredMarkers) {
    assert.ok(existsSync(join(barrierDir, marker)), `missing acceptance evidence: ${marker}`);
  }

  writeFileSync(
    join(artifactRoot, "dual-instance-results.json"),
    JSON.stringify({
      passed: true,
      appBinary,
      instances: [a, b],
      acceptance: {
        "IPC-01": { passed: true, distinctPids: true, distinctWebDriverPorts: true, sharedAppDataDir: true },
        "IPC-02": {
          passed: true,
          iterationsPerInstance: 12,
          instanceA: readMarker("ipc02-A-passed.json"),
          instanceB: readMarker("ipc02-B-passed.json")
        },
        "IPC-03": {
          passed: true,
          conflict: readMarker("ipc03-B-conflict.json"),
          unchangedHistory: readMarker("ipc03-B-verified.json")
        },
        "IPC-04": {
          passed: true,
          conflictAndRead: readMarker("ipc04-B-checked.json"),
          unchangedHistory: readMarker("ipc04-B-verified.json")
        },
        "IPC-05": {
          passed: true,
          unchangedWorkspace: readMarker("ipc05-B-checked.json")
        },
        "IPC-06": { passed: true, forcedTermination, recovery },
        "IPC-07": {
          passed: true,
          instanceA: readMarker("ipc07-A-passed.json"),
          instanceB: readMarker("ipc07-B-passed.json"),
          writes: [readMarker("ipc07-A-write-done.json"), readMarker("ipc07-B-write-done.json")]
        }
      },
      harness: { outcomes }
    }, null, 2)
  );
} catch (error) {
  failure = error;
  for (const child of childProcesses) terminateChild(child);
  const partialMarkers = {};
  for (const name of readdirSync(barrierDir)) {
    if (!name.endsWith(".json")) continue;
    try { partialMarkers[name] = readMarker(name); } catch { partialMarkers[name] = { unreadable: true }; }
  }
  writeFileSync(
    join(artifactRoot, "dual-instance-results.json"),
    JSON.stringify({
      passed: false,
      timedOut,
      error: String(error?.stack || error),
      appBinary,
      tempRoot,
      outcomes,
      forcedTermination,
      partialMarkers
    }, null, 2)
  );
} finally {
  clearTimeout(timeout);
  const databaseDir = join(appDataDir, "database");
  if (existsSync(databaseDir)) {
    const target = join(artifactRoot, "app-data");
    mkdirSync(target, { recursive: true });
    for (const file of ["workbench.sqlite", "workbench.sqlite-shm", "workbench.sqlite-wal"]) {
      const source = join(databaseDir, file);
      if (existsSync(source)) copyFileSync(source, join(target, file));
    }
  }
  const workspaceDir = join(appDataDir, "workspace");
  if (existsSync(workspaceDir)) {
    const target = join(artifactRoot, "workspace");
    mkdirSync(target, { recursive: true });
    for (const file of ["g72b-A.txt", "g72b-B.txt"]) {
      const source = join(workspaceDir, file);
      if (existsSync(source)) copyFileSync(source, join(target, file));
    }
  }
  if (existsSync(barrierDir)) {
    const target = join(artifactRoot, "barrier");
    mkdirSync(target, { recursive: true });
    for (const file of readdirSync(barrierDir)) {
      if (file.endsWith(".json")) copyFileSync(join(barrierDir, file), join(target, file));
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
  console.error(`WDIO temporary data preserved at: ${tempRoot}`);
  process.exitCode = 1;
} else {
  console.log("G7.2 real dual-instance IPC-01..IPC-07 acceptance passed.");
}
