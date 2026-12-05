import { invoke } from "@tauri-apps/api/core";

type Bootstrap = {
  role: "controller" | "worker";
  appDataDir: string;
  schemaVersion: number;
};

type Fixture = {
  itemId: string;
  itemInput: string;
  workspaceDir: string;
};

type Check = {
  name: string;
  passed: boolean;
  detail?: string;
};

type Report = {
  success: boolean;
  role: string;
  checks: Check[];
  errors: string[];
};

function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

function check(report: Report, name: string, passed: boolean, detail?: string): void {
  report.checks.push({ name, passed, ...(detail ? { detail } : {}) });
  if (!passed) {
    throw new Error(name + (detail ? ": " + detail : ""));
  }
}

async function waitFor(marker: string): Promise<void> {
  await invoke("ipc_test_wait_for_marker", { marker, timeoutMs: 90000 });
}

async function signal(marker: string): Promise<void> {
  await invoke("ipc_test_signal", { marker });
}

async function captureFailure(action: () => Promise<unknown>): Promise<string> {
  try {
    await action();
    return "";
  } catch (error) {
    return errorText(error);
  }
}

async function runController(report: Report, bootstrap: Bootstrap): Promise<void> {
  const fixture = await invoke<Fixture>("ipc_test_prepare");
  check(report, "synthetic fixture created", Boolean(fixture.itemId && fixture.workspaceDir));
  await signal("fixture-ready");

  await invoke("ipc_test_hold_lock", { domain: "query" });
  check(report, "controller acquired real TOP query lock", true);
  await waitFor("query-attempt-done");
  await invoke("ipc_test_release_lock", { domain: "query" });
  await signal("query-lock-released");
  await waitFor("query-released-observed");

  await invoke("ipc_test_hold_lock", { domain: "media" });
  check(report, "controller acquired real media mutation lock", true);
  await waitFor("media-attempt-done");
  await invoke("ipc_test_release_lock", { domain: "media" });
  await signal("media-lock-released");
  await waitFor("worker-final-done");

  report.success = true;
  check(report, "isolated database schema is current", bootstrap.schemaVersion === 7);
  await invoke("ipc_test_checkpoint", { report });

  // Hold the production media lock and let the parent runner forcibly
  // terminate this real Tauri process. The surviving instance must then
  // acquire the same lock through its own WebView IPC call.
  await invoke("ipc_test_hold_lock", { domain: "media" });
  check(report, "controller reacquired media lock before forced termination", true);
  await waitFor("crash-kill-requested");
  await waitFor("crash-owner-killed");
}

async function runWorker(report: Report, bootstrap: Bootstrap): Promise<void> {
  await waitFor("fixture-ready");
  const fixture = await invoke<Fixture>("ipc_test_prepare").catch(() => null);
  // The controller owns fixture creation. The worker receives the same
  // deterministic fixture identifiers without invoking any setup mutation.
  const itemId = fixture?.itemId ?? "987654321012345";
  const itemInput = fixture?.itemInput
    ?? "https://item.taobao.com/item.htm?id=" + itemId;
  const workspaceDir = fixture?.workspaceDir
    ?? await invoke<string>("ipc_test_get_workspace_path");

  await waitFor("query-lock-held");
  const queryError = await captureFailure(() =>
    invoke("delete_taobao_review_history", { itemInput }),
  );
  check(
    report,
    "real IPC delete is rejected while another app holds TOP query lock",
    queryError.includes("另一个应用进程正在查询或清除淘宝评价数据")
      || queryError.includes("已有淘宝评价查询正在进行"),
    queryError || "delete unexpectedly succeeded",
  );
  await signal("query-attempt-done");
  await waitFor("query-lock-released");
  await signal("query-released-observed");

  await waitFor("media-lock-held");
  const mediaError = await captureFailure(() =>
    invoke("delete_taobao_review_history", { itemInput }),
  );
  check(
    report,
    "real IPC delete is rejected while another app holds media lock",
    mediaError.includes("另一个应用进程正在处理媒体或素材目录"),
    mediaError || "delete unexpectedly succeeded",
  );

  const tasks = await invoke<{ total: number; tasks: unknown[] }>(
    "list_collection_tasks",
    {
      statusFilter: "all",
      platformFilter: "taobao",
      search: itemId,
      limit: 10,
      offset: 0,
    },
  );
  check(
    report,
    "read-only task listing remains available during media lock",
    tasks.total >= 1 && tasks.tasks.length >= 1,
    "task page returned " + tasks.total + " matching rows",
  );

  const workspaceError = await captureFailure(() =>
    invoke("set_workspace_directory", { selectedPath: workspaceDir }),
  );
  check(
    report,
    "workspace switch is rejected during media mutation",
    workspaceError.includes("另一个应用进程正在处理媒体或素材目录"),
    workspaceError || "workspace switch unexpectedly succeeded",
  );

  await signal("media-attempt-done");
  await waitFor("media-lock-released");

  const switched = await invoke<{
    workspaceDir: string;
    workspaceCustom: boolean;
  }>("set_workspace_directory", { selectedPath: workspaceDir });
  check(
    report,
    "workspace switch succeeds after lock release",
    switched.workspaceCustom && switched.workspaceDir === workspaceDir,
    switched.workspaceDir,
  );

  const deleted = await invoke<{
    sourceItemFound: boolean;
    deletedReviews: number;
    deletedQueries: number;
    deletedMediaReferences: number;
  }>("delete_taobao_review_history", { itemInput });
  check(
    report,
    "history deletion succeeds after both locks release",
    deleted.sourceItemFound
      && deleted.deletedReviews === 1
      && deleted.deletedQueries === 1
      && deleted.deletedMediaReferences === 1,
    JSON.stringify(deleted),
  );
  await signal("worker-final-done");

  await waitFor("crash-lock-held");
  await signal("crash-kill-requested");
  await waitFor("crash-owner-killed");

  const afterCrash = await invoke<{
    sourceItemFound: boolean;
    deletedReviews: number;
  }>("delete_taobao_review_history", { itemInput });
  check(
    report,
    "surviving app acquires media lock after lock-owner process is killed",
    !afterCrash.sourceItemFound && afterCrash.deletedReviews === 0,
    JSON.stringify(afterCrash),
  );

  const local = await invoke<{
    workspaceDir: string;
    workspaceCustom: boolean;
  }>("get_local_data_status");
  check(
    report,
    "workspace setting remains readable after peer process crash",
    local.workspaceCustom && local.workspaceDir === workspaceDir,
    local.workspaceDir,
  );
}

export async function runIpcTest(): Promise<void> {
  document.body.textContent = "正在执行双实例 Tauri IPC 集成测试…";
  const report: Report = {
    success: false,
    role: "unknown",
    checks: [],
    errors: [],
  };

  try {
    const bootstrap = await invoke<Bootstrap>("ipc_test_bootstrap");
    report.role = bootstrap.role;
    check(
      report,
      "both Tauri instances use isolated schema-v7 test data",
      bootstrap.schemaVersion === 7,
      "schema=" + bootstrap.schemaVersion + "; appDataDir=" + bootstrap.appDataDir,
    );

    if (bootstrap.role === "controller") {
      await runController(report, bootstrap);
      document.body.textContent = "控制进程已完成阶段检查，等待外部强制退出验收。";
      return;
    }

    await runWorker(report, bootstrap);
    report.success = true;
  } catch (error) {
    report.success = false;
    report.errors.push(errorText(error));
  }

  document.body.textContent = report.success
    ? "双实例 Tauri IPC 集成测试通过。"
    : "双实例 Tauri IPC 集成测试失败：" + report.errors.join("; ");

  await invoke("ipc_test_finish", { report });
}
