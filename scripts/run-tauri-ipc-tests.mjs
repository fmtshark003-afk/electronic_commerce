import { spawn } from "node:child_process";
import {
  access,
  mkdtemp,
  readFile,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const identifier = "com.electroniccommerce.workbench.ipc-test";
const executable = path.join(
  root,
  "src-tauri",
  "target",
  "release",
  process.platform === "win32" ? "ipc-test-runner.exe" : "ipc-test-runner",
);

const sleep = (milliseconds) =>
  new Promise((resolve) => setTimeout(resolve, milliseconds));

async function exists(filePath) {
  try {
    await access(filePath);
    return true;
  } catch {
    return false;
  }
}

function startApp(role, resultDir) {
  const child = spawn(executable, [], {
    cwd: root,
    env: {
      ...process.env,
      ECW_IPC_TEST_ROLE: role,
      ECW_IPC_TEST_RESULT_DIR: resultDir,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const output = { stdout: "", stderr: "" };
  child.stdout.setEncoding("utf8");
  child.stderr.setEncoding("utf8");
  child.stdout.on("data", (chunk) => {
    output.stdout = (output.stdout + chunk).slice(-50000);
  });
  child.stderr.on("data", (chunk) => {
    output.stderr = (output.stderr + chunk).slice(-50000);
  });
  const exit = new Promise((resolve) => {
    child.once("exit", (code, signal) => resolve({ code, signal }));
    child.once("error", (error) =>
      resolve({ code: 1, signal: null, error: error.message }),
    );
  });
  return { child, exit, output, role };
}

async function waitForFile(filePath, timeoutMs, apps = []) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await exists(filePath)) return;
    for (const app of apps) {
      if (app.child.exitCode !== null || app.child.signalCode !== null) {
        const result = await app.exit;
        throw new Error(
          app.role + " exited before creating " + filePath + ": " + JSON.stringify(result),
        );
      }
    }
    await sleep(50);
  }
  throw new Error("Timed out waiting for " + filePath);
}

async function waitForExit(app, timeoutMs) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error(app.role + " did not exit within " + timeoutMs + "ms")),
      timeoutMs,
    );
    app.exit.then((result) => {
      clearTimeout(timer);
      resolve(result);
    });
  });
}

async function readJson(filePath) {
  return JSON.parse(await readFile(filePath, "utf8"));
}

async function main() {
  await access(executable);
  const resultDir = await mkdtemp(path.join(tmpdir(), "ecw-tauri-ipc-"));
  let controller;
  let worker;
  let appDataDir;

  try {
    controller = startApp("controller", resultDir);
    const appDataFile = path.join(resultDir, "app-data-dir.txt");
    await waitForFile(appDataFile, 60000, [controller]);
    appDataDir = (await readFile(appDataFile, "utf8")).trim();

    if (path.basename(appDataDir).toLowerCase() !== identifier.toLowerCase()) {
      throw new Error(
        "Refusing to clean unexpected app-data path: " + appDataDir,
      );
    }

    const syncDir = path.join(appDataDir, "ipc-test-sync");
    await waitForFile(path.join(syncDir, "fixture-ready"), 60000, [controller]);

    worker = startApp("worker", resultDir);
    const crashRequest = path.join(syncDir, "crash-kill-requested");
    await waitForFile(crashRequest, 90000, [controller, worker]);

    if (controller.child.exitCode !== null || controller.child.signalCode !== null) {
      throw new Error("Controller exited before the forced-termination checkpoint");
    }

    // Deliberately terminate the actual Tauri process while it owns the OS
    // media lock. The other WebView process will then retry through production IPC.
    if (!controller.child.kill()) {
      throw new Error("Unable to terminate the Tauri lock-owner process");
    }
    const controllerExit = await waitForExit(controller, 15000);
    if (controllerExit.code === 0 && controllerExit.signal === null) {
      throw new Error("Controller exited normally; forced-termination test was not exercised");
    }

    await writeFile(
      path.join(syncDir, "crash-owner-killed"),
      "parent forcibly terminated the lock owner\n",
    );

    const workerExit = await waitForExit(worker, 120000);
    if (workerExit.code !== 0) {
      throw new Error(
        "Worker failed: " + JSON.stringify(workerExit) + "\n" + worker.output.stdout +
          "\n" + worker.output.stderr,
      );
    }

    const controllerReport = await readJson(
      path.join(resultDir, "controller-checkpoint.json"),
    );
    const workerReport = await readJson(path.join(resultDir, "worker.json"));

    if (controllerReport.success !== true) {
      throw new Error("Controller checkpoint reported failure: " + JSON.stringify(controllerReport));
    }
    if (workerReport.success !== true) {
      throw new Error("Worker reported failure: " + JSON.stringify(workerReport));
    }
    if (!Array.isArray(workerReport.checks) || workerReport.checks.some((item) => !item.passed)) {
      throw new Error("Worker report contains failed or missing checks");
    }

    const summary = {
      result: "PASS",
      platform: process.platform + "/" + process.arch,
      realTauriProcesses: 2,
      webviewIpc: true,
      controllerProcessForceKilledWhileHoldingMediaLock: true,
      controllerChecks: controllerReport.checks,
      workerChecks: workerReport.checks,
    };
    process.stdout.write(JSON.stringify(summary, null, 2) + "\n");
  } finally {
    for (const app of [worker, controller]) {
      if (app && app.child.exitCode === null && app.child.signalCode === null) {
        app.child.kill();
        await Promise.race([app.exit, sleep(5000)]);
      }
    }

    if (appDataDir && path.basename(appDataDir).toLowerCase() === identifier.toLowerCase()) {
      await rm(appDataDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 250 });
    }
    await rm(resultDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 250 });
  }
}

main().catch((error) => {
  process.stderr.write(String(error?.stack ?? error) + "\n");
  process.exitCode = 1;
});
