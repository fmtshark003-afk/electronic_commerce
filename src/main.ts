import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";

async function bootstrap() {
  if (import.meta.env.VITE_WDIO_TEST === "true") {
    await import("@wdio/tauri-plugin");
  }

  createApp(App).mount("#app");
}

void bootstrap();
