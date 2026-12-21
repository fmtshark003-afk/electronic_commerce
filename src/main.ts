import { createApp } from "vue";
import { invoke } from "@tauri-apps/api/core";
import App from "./App.vue";
import "./style.css";

async function bootstrap() {
  if (import.meta.env.VITE_WDIO_TEST === "true") {
    await import("@wdio/tauri-plugin");
  }

  createApp(App).mount("#app");
  // The installer smoke test waits for this IPC event. It proves the packaged
  // WebView loaded the built JS bundle and mounted Vue, not merely the Rust process.
  await invoke("report_frontend_ready");
}

void bootstrap();
