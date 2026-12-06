import { fileURLToPath } from "node:url";

const instance = process.env.WDIO_INSTANCE_ID;
const appBinary = process.env.WDIO_APP_BINARY;
const embeddedPort = Number(process.env.TAURI_WEBDRIVER_PORT);
const specFile = fileURLToPath(new URL(`./instances/${instance}.spec.mjs`, import.meta.url));

if (!["A", "B"].includes(instance)) {
  throw new Error("WDIO_INSTANCE_ID must be A or B");
}
if (!appBinary) {
  throw new Error("WDIO_APP_BINARY must point to the feature-enabled Tauri test binary");
}
if (!Number.isInteger(embeddedPort) || embeddedPort < 1024) {
  throw new Error("TAURI_WEBDRIVER_PORT must be a valid unprivileged port");
}

export const config = {
  runner: "local",
  specs: [specFile],
  maxInstances: 1,
  capabilities: [
    {
      browserName: "tauri",
      "tauri:options": {
        application: appBinary
      }
    }
  ],
  services: [
    [
      "@wdio/tauri-service",
      {
        appBinaryPath: appBinary,
        driverProvider: "embedded",
        embeddedPort,
        startTimeout: 90000,
        statusPollTimeout: 5000,
        captureBackendLogs: true,
        captureFrontendLogs: true
      }
    ]
  ],
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: {
    timeout: 150000,
    retries: 0
  },
  waitforTimeout: 10000,
  connectionRetryTimeout: 120000,
  connectionRetryCount: 1,
  logLevel: "info"
};
