import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";

if (import.meta.env.VITE_IPC_TEST === "1") {
  void import("./ipc-test")
    .then(({ runIpcTest }) => runIpcTest())
    .catch((error: unknown) => {
      document.body.textContent =
        "无法启动 Tauri IPC 集成测试：" +
        (error instanceof Error ? error.message : String(error));
    });
} else {
  createApp(App).mount("#app");
}
