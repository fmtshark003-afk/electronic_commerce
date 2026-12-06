import assert from "node:assert/strict";
import { spawn } from "node:child_process";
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

assert.ok(existsSync(appBinary), `WDIO test binary not found: ${appBinary}`);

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


function terminateChild(child) {
  if (!child.pid || child.exitCode !== null || child.signalCode !== null) return;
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

let timedOut = false;
const timeout = setTimeout(() => {
  timedOut = true;
  for (const child of childProcesses) terminateChild(child);
}, 210000);

let outcomes = [];
let failure = null;
try {
  outcomes = await Promise.all([runOne("A", 4445), runOne("B", 4446)]);
  if (timedOut) throw new Error("Dual-instance WDIO run exceeded 210 seconds");
  for (const outcome of outcomes) {
    assert.equal(outcome.code, 0, `WDIO instance ${outcome.instance} exited with code ${outcome.code}`);
  }

  const a = JSON.parse(readFileSync(join(barrierDir, "instance-A.json"), "utf8"));
  const b = JSON.parse(readFileSync(join(barrierDir, "instance-B.json"), "utf8"));
  assert.notEqual(a.pid, b.pid);
  assert.notEqual(a.webdriverPort, b.webdriverPort);
  assert.equal(a.appDataDir, b.appDataDir);
  assert.equal(a.schemaVersion, b.schemaVersion);

  const ipc05A = JSON.parse(readFileSync(join(barrierDir, "ipc-05-A-result.json"), "utf8"));
  const ipc05B = JSON.parse(readFileSync(join(barrierDir, "ipc-05-B-result.json"), "utf8"));
  const ipc06A = JSON.parse(readFileSync(join(barrierDir, "ipc-06-A-result.json"), "utf8"));
  const ipc06B = JSON.parse(readFileSync(join(barrierDir, "ipc-06-B-result.json"), "utf8"));
  const ipc07A = JSON.parse(readFileSync(join(barrierDir, "ipc-07-A-result.json"), "utf8"));
  const ipc07B = JSON.parse(readFileSync(join(barrierDir, "ipc-07-B-result.json"), "utf8"));
  assert.equal(ipc05A.workspaceCustom, true);
  assert.equal(ipc05B.workspaceDir, ipc05A.workspaceDir);
  assert.equal(ipc06A.workspaceCustom, false);
  assert.equal(ipc06B.workspaceDir, ipc06A.workspaceDir);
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
        instances: [a, b],
        ipcStages: {
          ipc05WorkspaceWriteVisibleAcrossProcesses: true,
          ipc06WorkspaceResetVisibleAcrossProcesses: true,
          ipc07DatabaseIntegrityOnBothInstances: true
        }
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
    const resultPath = join(barrierDir, `instance-${instance}.json`);
    if (existsSync(resultPath)) {
      results[instance] = JSON.parse(readFileSync(resultPath, "utf8"));
    }
  }
  const partialIpcStages = {};
  for (const stage of ["ipc-03-A-held", "ipc-03-B-result", "ipc-04-A-held", "ipc-04-B-result", "ipc-05-A-result", "ipc-05-B-result", "ipc-06-A-result", "ipc-06-B-result", "ipc-07-A-result", "ipc-07-B-result"]) {
    const stagePath = join(barrierDir, stage);
    if (existsSync(stagePath)) {
      partialIpcStages[stage] = stage.endsWith("-result")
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
        error: String(error?.stack || error),
        appBinary,
        tempRoot,
        outcomes,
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
  console.error(`WDIO temporary data preserved at: ${tempRoot}`);
  process.exitCode = 1;
} else {
  console.log("G7.2 real dual-instance IPC smoke passed.");
}
