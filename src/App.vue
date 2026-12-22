<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { parseTaobaoItem, type TaobaoItem } from "./domain/taobao-item.mjs";
import {
  collectionTaskRetryMessage,
  lastValidCollectionTaskOffset,
} from "./domain/collection-task.mjs";

type AppStatus = {
  appName: string;
  version: string;
  runtime: string;
};

type LocalDataStatus = {
  databaseReady: boolean;
  schemaVersion: number;
  workspaceDir: string;
  workspaceCustom: boolean;
  workspaceWarning: string | null;
};

type TaobaoReviewVideo = { url?: string | null; conver_url?: string | null; height?: string | null; width?: string | null };
type TaobaoReviewVideoList = { video?: TaobaoReviewVideo[] | null } | null;
type TaobaoReviewAppend = { appended_word_content?: string | null; interval_day?: string | null; review_pic_path_list?: string[] | null; video_list?: TaobaoReviewVideoList };
type TaobaoReview = { item_id?: string | null; sku_text?: string | null; review_word_content?: string | null; review_date?: string | null; review_pic_path_list?: string[] | null; append?: TaobaoReviewAppend | null; video_list?: TaobaoReviewVideoList };
type TaobaoReviewQuerySummary = { queryId: number; returnedCount: number; insertedCount: number; storedCount: number };
type TaobaoReviewHistory = { id: number; status: string; returnedCount: number; insertedCount: number; errorMessage: string | null; createdAt: string };
type TaobaoReviewMedia = { id: number; reviewId: number; mediaRole: string; mediaKind: string; status: string; relativePath: string | null; byteSize: number | null; mimeType: string | null; errorCode: string | null; sourceHost: string; rightsConfirmed: boolean; itemId?: string; platform?: string };
type TaobaoReviewSnapshot = { reviews: TaobaoReview[]; history: TaobaoReviewHistory[]; media: TaobaoReviewMedia[]; storedCount: number };
type TaobaoReviewDeletionSummary = { sourceItemFound: boolean; deletedReviews: number; deletedQueries: number; deletedMediaReferences: number; preservedAssets: number };
type TaobaoMediaDownloadResult = { mediaId: number; status: string; relativePath: string | null; byteSize: number | null; sha256: string | null; message: string };
type TaobaoArchivedAsset = { id: number; itemId: string; platform: string; mediaType: string; relativePath: string; mimeType: string | null; byteSize: number; sha256: string; rightsConfirmed: boolean; integrityStatus: "pending" | "verified" | "missing" | "corrupt"; createdAt: string; mediaRole: string; sourceHost: string };
type CollectionTask = {
  id: string;
  taskType: "review_query" | "media_download";
  platform: string;
  productId: string;
  status: string;
  state: "completed" | "empty" | "failed" | "pending" | "running" | "blocked";
  createdAt: string;
  updatedAt: string;
  errorCode: string | null;
  errorMessage: string | null;
  returnedCount: number;
  insertedCount: number;
  mediaId: number | null;
  reviewId: number | null;
  mediaRole: string | null;
  mediaKind: string | null;
  relativePath: string | null;
  byteSize: number | null;
  mimeType: string | null;
  rightsConfirmed: boolean;
  retryInput: string | null;
  sourceHost: string | null;
  canRetry: boolean;
  requiresRightsConfirmation: boolean;
};
type CollectionTaskPage = { tasks: CollectionTask[]; total: number; limit: number; offset: number };
type SidecarRuntimeStatus = {
  available: boolean;
  adapter: string;
  upstreamCommit: string;
  pythonVersion: string | null;
  browserVersion: string | null;
  reason: string | null;
};
type SidecarTaskSnapshot = {
  taskId: string;
  accountAlias: string;
  operation: string;
  state: "stopped" | "starting" | "ready" | "running" | "stopping" | "failed";
  pid: number | null;
  startedAtMs: number;
  finishedAtMs: number | null;
  exitCode: number | null;
  platformStatus: string | null;
  message: string;
  outputPreview: string;
};


type NavItem = {
  id: string;
  label: string;
  section?: string;
};

const navItems: NavItem[] = [
  { id: "overview", label: "工作总览", section: "工作台" },
  { id: "sourcing", label: "货源选品" },
  { id: "taobao", label: "淘宝评价" },
  { id: "assets", label: "本地素材库", section: "素材管理" },
  { id: "tasks", label: "采集任务" },
  { id: "publishing", label: "内容发布", section: "发布管理" },
  { id: "settings", label: "设置", section: "应用" },
];

const navIcons: Record<string, string> = { overview: "⌂", sourcing: "◇", taobao: "▤", assets: "▧", tasks: "◷", publishing: "↗", settings: "⚙" };

const selected = ref("overview");
const runtimeStatus = ref("正在检查桌面运行环境");
const databaseStatus = ref("本地数据库检查中");
const appVersion = ref("0.1.0");
const isDesktop = ref(false);
const hasLocalDatabase = ref(false);
const workspaceDir = ref("");
const workspaceCustom = ref(false);
const workspaceWarning = ref("");
const workspaceMessage = ref("");
const taobaoInput = ref("");
const taobaoResult = ref<TaobaoItem | null>(null);
const taobaoError = ref("");
const taobaoAppKey = ref("");
const taobaoAppSecret = ref("");
const taobaoSource = ref("");
const taobaoCredentialStatus = ref("尚未检查");
const taobaoCredentialMessage = ref("");
const taobaoCredentialBusy = ref(false);
const taobaoCredentialDeletePending = ref(false);
const taobaoReviews = ref<TaobaoReview[]>([]);
const taobaoReviewHistory = ref<TaobaoReviewHistory[]>([]);
const taobaoReviewMedia = ref<TaobaoReviewMedia[]>([]);
const taobaoStoredCount = ref(0);
const taobaoReviewDeletePending = ref(false);
const taobaoReviewDeleteBusy = ref(false);
const taobaoReviewDeleteItemInput = ref("");
const taobaoMediaBusyId = ref<number | null>(null);
const taobaoArchivedAssets = ref<TaobaoArchivedAsset[]>([]);
const taobaoAssetsBusy = ref(false);
const taobaoAssetsError = ref("");
const taobaoQueryBusy = ref(false);
const taobaoQueryMessage = ref("");
const taobaoQueryError = ref("");
const pendingRightsMedia = ref<TaobaoReviewMedia | null>(null);
const pendingRightsAsset = ref<TaobaoArchivedAsset | null>(null);
const rightsConfirmChecked = ref(false);
const rightsConfirmBusy = ref(false);
const rightsConfirmError = ref("");
const collectionTasks = ref<CollectionTask[]>([]);
const collectionTasksBusy = ref(false);
const collectionTasksError = ref("");
const collectionTasksMessage = ref("");
const collectionTaskActionId = ref<string | null>(null);
const collectionTaskStatusFilter = ref("all");
const collectionTaskPlatformFilter = ref("all");
const collectionTaskSearch = ref("");
const collectionTaskOffset = ref(0);
const collectionTaskTotal = ref(0);
const collectionTaskPageSize = 30;
const collectionTaskPageNumber = computed(
  () => Math.floor(collectionTaskOffset.value / collectionTaskPageSize) + 1,
);
const collectionTaskPageCount = computed(
  () => Math.max(1, Math.ceil(collectionTaskTotal.value / collectionTaskPageSize)),
);
const douyinAccountAlias = ref("creator");
const douyinRuntime = ref<SidecarRuntimeStatus | null>(null);
const douyinSidecarTask = ref<SidecarTaskSnapshot | null>(null);
const douyinSidecarBusy = ref(false);
const douyinSidecarMessage = ref("");
const douyinSidecarError = ref("");
const douyinSidecarTaskActive = computed(() => {
  const task = douyinSidecarTask.value;
  return task !== null && ["starting", "running", "stopping"].includes(task.state);
});
let douyinPollTimer: number | null = null;


function requestTaobaoMediaDownload(media: TaobaoReviewMedia) {
  if (media.rightsConfirmed) {
    void downloadTaobaoMedia(media.id);
    return;
  }
  pendingRightsAsset.value = null;
  pendingRightsMedia.value = media;
  rightsConfirmChecked.value = false;
  rightsConfirmError.value = "";
}

function requestArchivedAssetRightsConfirmation(asset: TaobaoArchivedAsset) {
  pendingRightsMedia.value = null;
  pendingRightsAsset.value = asset;
  rightsConfirmChecked.value = false;
  rightsConfirmError.value = "";
}

function closeRightsConfirmation() {
  if (rightsConfirmBusy.value) return;
  pendingRightsMedia.value = null;
  pendingRightsAsset.value = null;
  rightsConfirmChecked.value = false;
  rightsConfirmError.value = "";
}

async function confirmRightsAndContinue() {
  if (!rightsConfirmChecked.value || rightsConfirmBusy.value) return;
  rightsConfirmBusy.value = true;
  rightsConfirmError.value = "";
  try {
    if (pendingRightsMedia.value) {
      const mediaId = pendingRightsMedia.value.id;
      await invoke("confirm_taobao_review_media_rights", { mediaId });
      pendingRightsMedia.value = null;
      rightsConfirmChecked.value = false;
      await loadTaobaoReviewSnapshot();
      await downloadTaobaoMedia(mediaId);
    } else if (pendingRightsAsset.value) {
      const assetId = pendingRightsAsset.value.id;
      await invoke("confirm_taobao_archived_asset_rights", { assetId });
      pendingRightsAsset.value = null;
      rightsConfirmChecked.value = false;
      await loadTaobaoArchivedAssets();
    }
  } catch (error) {
    rightsConfirmError.value = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "保存权限确认失败，请重试。";
  } finally {
    rightsConfirmBusy.value = false;
  }
}

async function loadTaobaoArchivedAssets() {
  if (!isDesktop.value || taobaoAssetsBusy.value) return;
  taobaoAssetsBusy.value = true;
  taobaoAssetsError.value = "";
  try {
    taobaoArchivedAssets.value = await invoke<TaobaoArchivedAsset[]>("list_taobao_media_assets");
  } catch (error) {
    taobaoAssetsError.value = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "无法读取本地素材库。";
  } finally {
    taobaoAssetsBusy.value = false;
  }
}

function stopDouyinTaskPolling() {
  if (douyinPollTimer !== null) {
    window.clearInterval(douyinPollTimer);
    douyinPollTimer = null;
  }
}

function startDouyinTaskPolling() {
  if (douyinPollTimer !== null) return;
  douyinPollTimer = window.setInterval(() => {
    void refreshDouyinSidecarTask();
  }, 1000);
}

async function refreshDouyinRuntime() {
  if (!isDesktop.value) return;
  try {
    douyinRuntime.value = await invoke<SidecarRuntimeStatus>("get_douyin_runtime_status");
  } catch {
    douyinRuntime.value = {
      available: false,
      adapter: "social-auto-upload",
      upstreamCommit: "",
      pythonVersion: null,
      browserVersion: null,
      reason: "无法读取内置抖音运行环境状态。",
    };
  }
}

async function refreshDouyinSidecarTask() {
  if (!isDesktop.value) return;
  try {
    douyinSidecarTask.value = await invoke<SidecarTaskSnapshot | null>("get_douyin_sidecar_task_status");
    if (douyinSidecarTaskActive.value) startDouyinTaskPolling();
    else stopDouyinTaskPolling();
  } catch {
    douyinSidecarError.value = "无法读取抖音任务状态。";
    stopDouyinTaskPolling();
  }
}

function douyinTaskStateLabel(state: SidecarTaskSnapshot["state"]) {
  const labels: Record<SidecarTaskSnapshot["state"], string> = {
    stopped: "已停止",
    starting: "正在启动",
    ready: "任务结束",
    running: "运行中",
    stopping: "正在停止",
    failed: "执行失败",
  };
  return labels[state];
}

function douyinPlatformStatusLabel(status: string | null) {
  const labels: Record<string, string> = {
    authenticated: "登录有效",
    not_authenticated: "本机未保存登录态",
    unknown: "未能确认登录状态",
    login_flow_completed_check_required: "登录流程已结束，待检查",
  };
  return status ? labels[status] ?? "结果待确认" : "尚无平台状态结论";
}

function sidecarErrorMessage(error: unknown) {
  return error instanceof Error
    ? error.message
    : typeof error === "string"
      ? error
      : "抖音任务未能启动，请检查运行环境后重试。";
}

async function startDouyinLogin() {
  if (
    !isDesktop.value ||
    !douyinRuntime.value?.available ||
    !douyinAccountAlias.value.trim() ||
    douyinSidecarBusy.value ||
    douyinSidecarTaskActive.value
  ) return;

  douyinSidecarBusy.value = true;
  douyinSidecarError.value = "";
  douyinSidecarMessage.value = "";
  try {
    douyinSidecarTask.value = await invoke<SidecarTaskSnapshot>("start_douyin_login", {
      accountAlias: douyinAccountAlias.value.trim(),
    });
    douyinSidecarMessage.value = "已由你主动启动登录流程。请在弹出的浏览器中完成扫码或验证，结束后再检查登录状态。";
    startDouyinTaskPolling();
  } catch (error) {
    douyinSidecarError.value = sidecarErrorMessage(error);
  } finally {
    douyinSidecarBusy.value = false;
  }
}

async function checkDouyinLogin() {
  if (
    !isDesktop.value ||
    !douyinRuntime.value?.available ||
    !douyinAccountAlias.value.trim() ||
    douyinSidecarBusy.value ||
    douyinSidecarTaskActive.value
  ) return;

  douyinSidecarBusy.value = true;
  douyinSidecarError.value = "";
  douyinSidecarMessage.value = "";
  try {
    douyinSidecarTask.value = await invoke<SidecarTaskSnapshot>("check_douyin_login", {
      accountAlias: douyinAccountAlias.value.trim(),
    });
    douyinSidecarMessage.value = "登录状态检查已启动。只有上游明确返回 valid 且进程正常退出才显示登录有效；invalid 或网络异常均按未知处理。";
    startDouyinTaskPolling();
  } catch (error) {
    douyinSidecarError.value = sidecarErrorMessage(error);
  } finally {
    douyinSidecarBusy.value = false;
  }
}

async function cancelDouyinTask() {
  const task = douyinSidecarTask.value;
  if (!task || !douyinSidecarTaskActive.value || douyinSidecarBusy.value) return;
  douyinSidecarBusy.value = true;
  douyinSidecarError.value = "";
  try {
    douyinSidecarTask.value = await invoke<SidecarTaskSnapshot>("cancel_douyin_sidecar_task", {
      taskId: task.taskId,
    });
    startDouyinTaskPolling();
  } catch (error) {
    douyinSidecarError.value = sidecarErrorMessage(error);
  } finally {
    douyinSidecarBusy.value = false;
  }
}

function selectPage(pageId: string) {
  selected.value = pageId;
  if (pageId === "publishing") {
    void refreshDouyinRuntime();
    void refreshDouyinSidecarTask();
  } else if (pageId === "tasks") {
    void loadCollectionTasks(true);
  } else if (pageId === "assets") {
    void loadTaobaoArchivedAssets();
  } else if (pageId === "taobao" && taobaoResult.value) {
    // The assets page reconciles files against SQLite. Refresh the selected
    // item's snapshot when returning so newly detected missing/corrupt media
    // becomes retryable immediately instead of leaving a stale "saved" row.
    void loadTaobaoReviewSnapshot();
  }
}

async function refreshTaobaoCredentials() {
  if (!isDesktop.value) {
    taobaoCredentialStatus.value = "仅支持桌面端配置";
    return;
  }
  try {
    const [appKey, appSecret, source] = await Promise.all([
      invoke<boolean>("platform_credential_exists", { platform: "taobao", credentialName: "app_key" }),
      invoke<boolean>("platform_credential_exists", { platform: "taobao", credentialName: "app_secret" }),
      invoke<boolean>("platform_credential_exists", { platform: "taobao", credentialName: "source" }),
    ]);
    const count = [appKey, appSecret, source].filter(Boolean).length;
    taobaoCredentialStatus.value = count === 3 ? "三项配置齐全" : `已配置 ${count}/3 项`;
  } catch {
    taobaoCredentialStatus.value = "无法读取系统凭证库";
  }
}

async function deleteTaobaoCredentials() {
  if (!isDesktop.value || taobaoCredentialBusy.value || !taobaoCredentialDeletePending.value) return;

  taobaoCredentialBusy.value = true;
  taobaoCredentialMessage.value = "";
  let deletedCount = 0;
  let failedCount = 0;
  try {
    for (const credentialName of ["app_key", "app_secret", "source"]) {
      try {
        const deleted = await invoke<boolean>("delete_platform_credential", {
          platform: "taobao",
          credentialName,
        });
        if (deleted) deletedCount += 1;
      } catch {
        failedCount += 1;
      }
    }

    if (failedCount === 0) {
      taobaoAppKey.value = "";
      taobaoAppSecret.value = "";
      taobaoSource.value = "";
      taobaoCredentialMessage.value = deletedCount > 0
        ? `已从本机系统凭证库删除 ${deletedCount} 项淘宝凭证。`
        : "本机没有发现已保存的淘宝凭证。";
    } else {
      taobaoCredentialMessage.value = `已删除 ${deletedCount} 项，另有 ${failedCount} 项删除失败；请检查配置状态后重试。`;
    }
    await refreshTaobaoCredentials();
  } finally {
    taobaoCredentialDeletePending.value = false;
    taobaoCredentialBusy.value = false;
  }
}

async function saveTaobaoCredentials() {
  if (!isDesktop.value || taobaoCredentialBusy.value || taobaoCredentialDeletePending.value) return;
  const entries = [
    ["app_key", taobaoAppKey.value.trim()],
    ["app_secret", taobaoAppSecret.value],
    ["source", taobaoSource.value.trim()],
  ] as const;
  if (entries.some(([, value]) => !value.trim())) {
    taobaoCredentialMessage.value = "请完整填写 AppKey、AppSecret 和管理员分配的 source。";
    return;
  }

  taobaoCredentialBusy.value = true;
  taobaoCredentialMessage.value = "";
  try {
    for (const [credentialName, secret] of entries) {
      await invoke("set_platform_credential", {
        platform: "taobao",
        credentialName,
        secret,
      });
    }
    taobaoAppSecret.value = "";
    taobaoCredentialMessage.value = "凭证已保存到本机系统安全凭证库。";
    await refreshTaobaoCredentials();
    await refreshDouyinRuntime();
    await refreshDouyinSidecarTask();
  } catch {
    taobaoCredentialMessage.value = "保存未完整完成。请重新检查三项配置状态后再试。";
    await refreshTaobaoCredentials();
  } finally {
    taobaoCredentialBusy.value = false;
  }
}

function clearTaobaoResult() {
  taobaoResult.value = null;
  taobaoError.value = "";
  taobaoReviews.value = [];
  taobaoReviewHistory.value = [];
  taobaoReviewMedia.value = [];
  taobaoStoredCount.value = 0;
  taobaoReviewDeletePending.value = false;
  taobaoReviewDeleteItemInput.value = "";
  taobaoQueryMessage.value = "";
  taobaoQueryError.value = "";
}

async function loadTaobaoReviewSnapshot() {
  if (!isDesktop.value || !taobaoResult.value) return;
  try {
    const snapshot = await invoke<TaobaoReviewSnapshot>("get_taobao_review_snapshot", {
      itemInput: taobaoInput.value,
    });
    taobaoReviews.value = snapshot.reviews;
    taobaoReviewHistory.value = snapshot.history;
    taobaoReviewMedia.value = snapshot.media;
    taobaoStoredCount.value = snapshot.storedCount;
  } catch (error) {
    taobaoQueryError.value = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "无法读取本地评价历史。";
  }
}

function beginTaobaoReviewHistoryDeletion() {
  if (
    !isDesktop.value ||
    !taobaoResult.value ||
    taobaoReviewDeletePending.value ||
    taobaoReviewDeleteBusy.value ||
    taobaoQueryBusy.value ||
    taobaoMediaBusyId.value !== null
  ) return;

  taobaoReviewDeleteItemInput.value = taobaoInput.value;
  taobaoReviewDeletePending.value = true;
}

function cancelTaobaoReviewHistoryDeletion() {
  if (taobaoReviewDeleteBusy.value) return;
  taobaoReviewDeletePending.value = false;
  taobaoReviewDeleteItemInput.value = "";
}

async function deleteTaobaoReviewHistory() {
  if (
    !isDesktop.value ||
    !taobaoResult.value ||
    taobaoReviewDeleteBusy.value ||
    !taobaoReviewDeletePending.value ||
    !taobaoReviewDeleteItemInput.value ||
    taobaoQueryBusy.value ||
    taobaoMediaBusyId.value !== null
  ) return;

  taobaoReviewDeleteBusy.value = true;
  taobaoQueryError.value = "";
  try {
    const summary = await invoke<TaobaoReviewDeletionSummary>("delete_taobao_review_history", {
      itemInput: taobaoReviewDeleteItemInput.value,
    });
    taobaoReviews.value = [];
    taobaoReviewHistory.value = [];
    taobaoReviewMedia.value = [];
    taobaoStoredCount.value = 0;
    taobaoReviewDeletePending.value = false;
    taobaoReviewDeleteItemInput.value = "";
    taobaoQueryMessage.value = summary.sourceItemFound
      ? "已清除 " + summary.deletedReviews + " 条评价、" + summary.deletedQueries + " 次查询记录及 " + summary.deletedMediaReferences + " 条媒体来源记录；" + summary.preservedAssets + " 个已归档文件仍保留在素材库。"
      : "没有找到该商品的本地评价记录。";
    await loadTaobaoArchivedAssets();
  } catch (error) {
    taobaoQueryError.value = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "清除本地评价记录失败，请刷新后重试。";
  } finally {
    taobaoReviewDeleteBusy.value = false;
  }
}

function mediaRoleLabel(role: string) {
  const labels: Record<string, string> = {
    review_image: "主评图片",
    append_image: "追评图片",
    review_video: "主评视频",
    append_video: "追评视频",
    review_video_cover: "主评视频封面",
    append_video_cover: "追评视频封面",
  };
  return labels[role] ?? "评价媒体";
}

function mediaStatusLabel(status: string) {
  const labels: Record<string, string> = {
    pending: "待下载",
    downloading: "下载中",
    saved: "已归档",
    failed: "下载失败",
    blocked: "安全策略阻止",
  };
  return labels[status] ?? status;
}

async function downloadTaobaoMedia(mediaId: number) {
  if (!isDesktop.value || taobaoMediaBusyId.value !== null || taobaoReviewDeletePending.value || taobaoReviewDeleteBusy.value) return;
  taobaoMediaBusyId.value = mediaId;
  taobaoQueryError.value = "";
  try {
    const result = await invoke<TaobaoMediaDownloadResult>("download_taobao_review_media", {
      mediaId,
    });
    taobaoQueryMessage.value = result.message;
    await loadTaobaoReviewSnapshot();
    await loadTaobaoArchivedAssets();
    if (selected.value === "tasks") await loadCollectionTasks();
  } catch (error) {
    taobaoQueryError.value = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "媒体下载失败，请稍后重试。";
    await loadTaobaoReviewSnapshot();
    if (selected.value === "tasks") await loadCollectionTasks();
  } finally {
    taobaoMediaBusyId.value = null;
  }
}

async function recognizeTaobaoItem() {
  clearTaobaoResult();
  try {
    taobaoResult.value = isDesktop.value
      ? await invoke<TaobaoItem>("validate_taobao_item_input", { input: taobaoInput.value })
      : parseTaobaoItem(taobaoInput.value);
    if (taobaoResult.value && isDesktop.value) {
      await loadTaobaoReviewSnapshot();
    }
  } catch (error) {
    taobaoError.value = error instanceof Error ? error.message : typeof error === "string" ? error : "无法识别商品链接";
  }
}


async function queryTaobaoReviews() {
  if (!isDesktop.value || taobaoQueryBusy.value || taobaoReviewDeletePending.value || taobaoReviewDeleteBusy.value) return;
  taobaoQueryError.value = "";
  taobaoQueryMessage.value = "";
  if (!taobaoResult.value) {
    await recognizeTaobaoItem();
    if (!taobaoResult.value) return;
  }

  taobaoQueryBusy.value = true;
  try {
    const summary = await invoke<TaobaoReviewQuerySummary>("fetch_taobao_reviews", {
      itemInput: taobaoInput.value,
    });
    await loadTaobaoReviewSnapshot();
    taobaoQueryMessage.value = summary.returnedCount
      ? `查询成功：返回 ${summary.returnedCount} 条，新增 ${summary.insertedCount} 条，本地累计 ${summary.storedCount} 条。`
      : "接口调用成功，但当前商品没有返回评价。查询记录已保存。";
  } catch (error) {
    taobaoQueryError.value = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "评价查询失败，请检查凭证、source 和网络后重试。";
    await loadTaobaoReviewSnapshot();
  } finally {
    taobaoQueryBusy.value = false;
  }
}


async function loadCollectionTasks(resetOffset = false) {
  if (!isDesktop.value || collectionTasksBusy.value) return;
  if (resetOffset) collectionTaskOffset.value = 0;
  collectionTasksBusy.value = true;
  collectionTasksError.value = "";
  try {
    const requestPage = (offset: number) => invoke<CollectionTaskPage>("list_collection_tasks", {
      statusFilter: collectionTaskStatusFilter.value,
      platformFilter: collectionTaskPlatformFilter.value === "all"
        ? null
        : collectionTaskPlatformFilter.value,
      search: collectionTaskSearch.value.trim() || null,
      limit: collectionTaskPageSize,
      offset,
    });
    let page = await requestPage(collectionTaskOffset.value);
    const lastValidOffset = lastValidCollectionTaskOffset(page.total, page.limit);
    if (page.offset > lastValidOffset) {
      page = await requestPage(lastValidOffset);
    }
    collectionTasks.value = page.tasks;
    collectionTaskTotal.value = page.total;
    collectionTaskOffset.value = page.offset;
  } catch (error) {
    const message = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "";
    collectionTasksError.value = message.includes("正在处理媒体")
      || message.includes("已有媒体数据操作")
      ? "媒体下载或素材校验正在进行，请稍后刷新任务。"
      : "读取本地任务失败，请检查数据库状态后重试。";
  } finally {
    collectionTasksBusy.value = false;
  }
}

function collectionTaskTypeLabel(task: CollectionTask) {
  return task.taskType === "review_query" ? "评价查询" : "媒体下载";
}

function collectionTaskStatusLabel(task: CollectionTask) {
  if (task.state === "completed") return "已完成";
  if (task.state === "empty") return "无结果";
  if (task.state === "failed") return "失败";
  if (task.state === "pending") return "待处理";
  if (task.state === "running") return "处理中";
  if (task.state === "blocked") return "安全拦截";
  return task.status;
}

function collectionTaskStatusClass(task: CollectionTask) {
  if (task.state === "completed") return "completed";
  if (task.state === "empty") return "empty";
  if (task.state === "failed" || task.state === "blocked") return "failed";
  if (task.state === "running") return "running";
  return "pending";
}

function collectionTaskTime(value: string) {
  const date = new Date(value.replace(" ", "T") + (value.endsWith("Z") ? "" : "Z"));
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString();
}

async function retryCollectionTask(task: CollectionTask) {
  if (
    !isDesktop.value ||
    !task.canRetry ||
    collectionTaskActionId.value ||
    taobaoReviewDeletePending.value ||
    taobaoReviewDeleteBusy.value ||
    pendingRightsMedia.value !== null ||
    pendingRightsAsset.value !== null ||
    rightsConfirmBusy.value
  ) return;
  collectionTaskActionId.value = task.id;
  collectionTasksMessage.value = "";
  collectionTasksError.value = "";
  try {
    if (task.taskType === "review_query") {
      if (!task.retryInput) throw new Error("缺少可重试的商品来源");
      const summary = await invoke<TaobaoReviewQuerySummary>("fetch_taobao_reviews", {
        itemInput: task.retryInput,
      });
      collectionTasksMessage.value = collectionTaskRetryMessage(summary);
      await loadCollectionTasks();
    } else if (task.mediaId !== null) {
      const media: TaobaoReviewMedia = {
        id: task.mediaId,
        reviewId: task.reviewId ?? 0,
        itemId: task.productId,
        platform: task.platform,
        mediaRole: task.mediaRole ?? "review_image",
        mediaKind: task.mediaKind ?? "image",
        status: task.status,
        relativePath: task.relativePath,
        byteSize: task.byteSize,
        mimeType: task.mimeType,
        errorCode: task.errorCode,
        sourceHost: task.sourceHost ?? "未知来源",
        rightsConfirmed: task.rightsConfirmed,
      };
      requestTaobaoMediaDownload(media);
      if (task.rightsConfirmed) {
        collectionTasksMessage.value = "已提交媒体下载，完成后会自动刷新任务状态。";
      }
    }
  } catch {
    collectionTasksError.value = "任务操作未完成。请检查淘宝开放平台配置、网络和本地素材目录后重试。";
    await loadCollectionTasks();
  } finally {
    collectionTaskActionId.value = null;
  }
}

async function changeCollectionTaskPage(direction: -1 | 1) {
  const nextOffset = collectionTaskOffset.value + direction * collectionTaskPageSize;
  if (nextOffset < 0 || nextOffset >= collectionTaskTotal.value) return;
  collectionTaskOffset.value = nextOffset;
  await loadCollectionTasks();
}

const selectedPage = computed(
  () => navItems.find((item) => item.id === selected.value) ?? navItems[0],
);

const pageDescriptions: Record<string, { title: string; description: string; status: string }> = {
  sourcing: {
    title: "货源选品",
    description: "整理 1688 等货源信息。接口和授权方式核验通过后，再开放真实采集。",
    status: "接入准备中",
  },
  taobao: {
    title: "淘宝评价",
    description: "通过淘宝开放平台查询商品评价、追评及媒体信息。",
    status: "P1 · 首个真实 POC",
  },
  assets: {
    title: "本地素材库",
    description: "淘宝评价媒体已可归档到本机；统一素材筛选、预览和授权管理继续建设中。",
    status: "P1.1 · 媒体归档已接入",
  },
  tasks: {
    title: "采集任务",
    description: "统一查看当前已接入的淘宝评价查询和媒体归档任务，支持筛选、分页及安全重试。",
    status: "G7.1 · 首批真实任务已接入",
  },
  publishing: {
    title: "内容发布",
    description: "先验证抖音浏览器发布适配器；小红书签名服务尚未接入。每次执行前由你确认账号、素材和文案。",
    status: "P1 · 上游适配器验证中",
  },
  settings: {
    title: "设置",
    description: "管理本地工作目录、平台凭证状态、应用版本和运行日志。",
    status: "基础能力待实现",
  },
};

const pageInfo = computed(() => pageDescriptions[selected.value]);

function applyLocalDataStatus(localData: LocalDataStatus) {
  hasLocalDatabase.value = localData.databaseReady;
  databaseStatus.value = localData.databaseReady
    ? `SQLite v${localData.schemaVersion} 已就绪`
    : "本地数据库不可用";
  workspaceDir.value = localData.workspaceDir;
  workspaceCustom.value = localData.workspaceCustom;
  workspaceWarning.value = localData.workspaceWarning ?? "";
}

async function chooseWorkspaceDirectory() {
  if (!isDesktop.value) return;

  workspaceMessage.value = "";
  try {
    const selectedPath = await open({
      directory: true,
      multiple: false,
      title: "选择素材保存目录",
    });
    if (typeof selectedPath !== "string") return;

    const localData = await invoke<LocalDataStatus>("set_workspace_directory", {
      selectedPath,
    });
    applyLocalDataStatus(localData);
    workspaceMessage.value = "素材保存位置已更新";
  } catch {
    workspaceWarning.value = "目录设置失败，请确认所选文件夹可访问。";
  }
}

async function resetWorkspaceDirectory() {
  if (!isDesktop.value) return;

  workspaceMessage.value = "";
  try {
    const localData = await invoke<LocalDataStatus>("reset_workspace_directory");
    applyLocalDataStatus(localData);
    workspaceMessage.value = "已恢复默认素材保存位置";
  } catch {
    workspaceWarning.value = "恢复默认目录失败，请稍后重试。";
  }
}

onMounted(async () => {
  try {
    const status = await invoke<AppStatus>("get_app_status");
    appVersion.value = status.version;
    runtimeStatus.value = "桌面容器已连接";
    isDesktop.value = true;
    await refreshTaobaoCredentials();
  } catch {
    runtimeStatus.value = "前端预览模式";
  }

  try {
    const localData = await invoke<LocalDataStatus>("get_local_data_status");
    applyLocalDataStatus(localData);
  } catch {
    databaseStatus.value = "本地数据库不可用";
  }
});

onUnmounted(() => {
  stopDouyinTaskPolling();
});
</script>

<template>
  <div class="app-shell">
    <aside class="sidebar">
      <div class="brand">
        <div class="brand-mark">EC</div>
        <div class="brand-copy">
          <strong>电商工作台</strong>
          <span>LOCAL COMMERCE DESK</span>
        </div>
      </div>

      <div class="workspace-switch">
        <div class="workspace-avatar">工</div>
        <div class="workspace-copy">
          <strong>本地工作空间</strong>
          <span>数据保存在此设备</span>
        </div>
        <span class="switch-chevron">⌄</span>
      </div>

      <nav class="navigation" aria-label="主导航">
        <template v-for="item in navItems" :key="item.id">
          <div v-if="item.section" class="nav-section">{{ item.section }}</div>
          <button
            class="nav-item"
            :class="{ active: selected === item.id }"
            type="button"
            @click="selectPage(item.id)"
          >
            <span class="nav-icon" aria-hidden="true">
              {{ navIcons[item.id] }}
            </span>
            <span>{{ item.label }}</span>
            <span v-if="item.id === 'taobao'" class="nav-dot"></span>
          </button>
        </template>
      </nav>

      <div class="sidebar-bottom">
        <div class="privacy-note">
          <span class="privacy-icon">⌑</span>
          <div>
            <strong>本地优先</strong>
            <p>素材和任务记录保存在本机</p>
          </div>
        </div>
        <div class="user-row">
          <div class="user-avatar">蜗</div>
          <div class="user-copy">
            <strong>本机用户</strong>
            <span>桌面版 · {{ appVersion }}</span>
          </div>
          <span class="more">···</span>
        </div>
      </div>
    </aside>

    <main class="main-panel">
      <header class="topbar">
        <div class="breadcrumb">
          <span>工作台</span>
          <span class="breadcrumb-divider">/</span>
          <strong>{{ selectedPage.label }}</strong>
        </div>
        <div class="topbar-right">
          <span class="runtime-indicator" :class="{ connected: isDesktop }">
            <i></i>{{ runtimeStatus }}
          </span>
          <span class="runtime-indicator" :class="{ connected: hasLocalDatabase }">
            <i></i>{{ databaseStatus }}
          </span>
          <span class="app-version">v{{ appVersion }}</span>
        </div>
      </header>

      <div v-if="selected === 'overview'" class="page-content">
        <section class="welcome-row">
          <div>
            <div class="eyebrow">YOUR LOCAL COMMERCE WORKSPACE</div>
            <h1>把选品、素材和发布，<span>放在一个地方。</span></h1>
            <p class="welcome-description">
              先把一条真实工作链路跑通。平台能力逐项接入，素材和账号始终由你掌握。
            </p>
          </div>
          <div class="welcome-illustration" aria-hidden="true">
            <div class="orbit orbit-one"></div>
            <div class="orbit orbit-two"></div>
            <div class="orbit-core">EC</div>
            <div class="orbit-node node-one">选</div>
            <div class="orbit-node node-two">存</div>
            <div class="orbit-node node-three">发</div>
          </div>
        </section>

        <section class="section-block">
          <div class="section-heading">
            <div>
              <h2>工作入口</h2>
              <p>从你现在要做的事情开始</p>
            </div>
            <span class="section-caption">首期接入</span>
          </div>

          <div class="workflow-grid">
            <button class="workflow-card" type="button" @click="selected = 'sourcing'">
              <div class="workflow-icon sourcing-icon">◇</div>
              <div class="workflow-meta"><span>01 / 选品</span><span class="status-pill muted">准备中</span></div>
              <h3>货源选品</h3>
              <p>整理商品信息与货源链接，逐步接入 1688 能力。</p>
              <span class="card-link">进入选品 <b>→</b></span>
            </button>

            <button class="workflow-card featured" type="button" @click="selectPage('taobao')">
              <div class="workflow-icon taobao-icon">▤</div>
              <div class="workflow-meta"><span>02 / 评价素材</span><span class="status-pill current">当前优先</span></div>
              <h3>淘宝评价</h3>
              <p>查询评价、追评及媒体信息，整理有权使用的素材。</p>
              <span class="card-link">查看 POC <b>→</b></span>
            </button>

            <button class="workflow-card" type="button" @click="selectPage('assets')">
              <div class="workflow-icon assets-icon">▧</div>
              <div class="workflow-meta"><span>03 / 资产管理</span><span class="status-pill muted">准备中</span></div>
              <h3>本地素材库</h3>
              <p>按商品、来源和任务归档，文件校验信息一并保存。</p>
              <span class="card-link">查看素材库 <b>→</b></span>
            </button>

            <button class="workflow-card" type="button" @click="selected = 'publishing'">
              <div class="workflow-icon publish-icon">↗</div>
              <div class="workflow-meta"><span>04 / 内容发布</span><span class="status-pill muted">适配器验证中</span></div>
              <h3>内容发布</h3>
              <p>先验证抖音浏览器发布流程；小红书适配器暂未开放。</p>
              <span class="card-link">查看发布流程 <b>→</b></span>
            </button>
          </div>
        </section>

        <section class="section-block lower-grid">
          <div class="panel-card progress-card">
            <div class="section-heading compact">
              <div><h2>研发进度</h2><p>按真实验收结果更新</p></div>
              <span class="progress-number">01 <small>/ 04</small></span>
            </div>
            <div class="progress-track"><span></span></div>
            <div class="progress-labels"><span>项目基线</span><span>淘宝 POC</span><span>F2 封装</span><span>抖音发布</span></div>
            <div class="progress-footnote"><i></i> 当前优先：淘宝真实接口与媒体归档</div>
          </div>

          <div class="panel-card status-card">
            <div class="section-heading compact">
              <div><h2>接入状态</h2><p>需要配置或完成审核的项目</p></div>
            </div>
            <div class="connection-row">
              <span class="connection-logo taobao-logo">淘</span>
              <div class="connection-copy"><strong>淘宝开放平台</strong><span>等待 AppKey 与 source 配置</span></div>
              <span class="connection-state pending">待配置</span>
            </div>
            <div class="connection-row">
              <span class="connection-logo f2-logo">F2</span>
              <div class="connection-copy"><strong>F2 媒体能力</strong><span>许可证与安全审计</span></div>
              <span class="connection-state review">审核中</span>
            </div>
            <div class="connection-row">
              <span class="connection-logo douyin-logo">抖</span>
              <div class="connection-copy"><strong>抖音开放平台</strong><span>等待应用权限与 OAuth</span></div>
              <span class="connection-state pending">待授权</span>
            </div>
          </div>
        </section>

        <footer class="page-footer">
          <span>电商工作台 · 本地优先</span>
          <span>平台能力以官方授权与实际验收为准</span>
        </footer>
      </div>

      <div v-else-if="selected === 'taobao'" class="page-content subpage-content">
        <div class="subpage-heading">
          <h1>淘宝评价</h1>
          <p>输入淘宝或天猫商品详情链接，先识别商品，再调用官方接口查询评价。</p>
        </div>
        <section class="workspace-settings-card">
          <form class="taobao-input-form" @submit.prevent="recognizeTaobaoItem">
            <label for="taobao-item-input">商品链接或 ID</label>
            <input id="taobao-item-input" v-model="taobaoInput" type="text" maxlength="4096" :disabled="taobaoReviewDeletePending || taobaoReviewDeleteBusy"
              placeholder="https://item.taobao.com/item.htm?id=..." autocomplete="off"
              @input="clearTaobaoResult" aria-describedby="taobao-input-help" :aria-invalid="!!taobaoError" />
            <p id="taobao-input-help">支持完整商品详情链接或纯数字 ID。暂不支持短链接。</p>
            <div class="workspace-actions">
              <button class="back-button" type="submit" :disabled="!taobaoInput.trim() || taobaoReviewDeletePending || taobaoReviewDeleteBusy">识别商品</button>
              <button class="secondary-button" type="button" :disabled="taobaoReviewDeletePending || taobaoReviewDeleteBusy" @click="taobaoInput = ''; clearTaobaoResult()">清空</button>
            </div>
          </form>
          <p v-if="taobaoError" class="workspace-warning" role="alert">{{ taobaoError }}</p>
          <div v-if="taobaoResult" class="taobao-result" role="status">
            <strong>已识别商品 ID</strong>
            <code>{{ taobaoResult.itemId }}</code>
            <span>{{ taobaoResult.platform === 'taobao' ? '淘宝' : taobaoResult.platform === 'tmall' ? '天猫' : '平台待确认' }}</span>
          </div>
          <div class="workspace-actions review-query-actions">
            <button class="back-button" type="button" :disabled="!isDesktop || !taobaoResult || taobaoQueryBusy || taobaoReviewDeletePending || taobaoReviewDeleteBusy" @click="queryTaobaoReviews">
              {{ taobaoQueryBusy ? "正在查询..." : "查询商品评价" }}
            </button>
          </div>
          <p v-if="taobaoQueryMessage" class="workspace-message" role="status">{{ taobaoQueryMessage }}</p>
          <p v-if="taobaoQueryError" class="workspace-warning" role="alert">{{ taobaoQueryError }}</p>
          <section v-if="taobaoReviewHistory.length || taobaoStoredCount > 0 || taobaoReviewMedia.length" class="review-history-section">
            <div class="review-section-heading">
              <div>
                <h2>本地查询历史</h2>
                <p>共保存 {{ taobaoStoredCount }} 条去重评价，最近保留 20 次查询记录。</p>
              </div>
              <div class="workspace-actions">
                <button class="secondary-button" type="button" :disabled="taobaoReviewDeletePending || taobaoReviewDeleteBusy || taobaoQueryBusy || taobaoMediaBusyId !== null" @click="loadTaobaoReviewSnapshot">刷新历史</button>
                <button class="secondary-button" type="button" :disabled="!isDesktop || taobaoReviewDeletePending || taobaoReviewDeleteBusy || taobaoQueryBusy || taobaoMediaBusyId !== null" @click="beginTaobaoReviewHistoryDeletion">
                  清除本地评价记录
                </button>
              </div>
            </div>
            <div v-if="taobaoReviewDeletePending" class="workspace-warning" role="alert">
              <p>确认清除{{ taobaoResult?.platform === "tmall" ? "天猫" : "淘宝" }}商品 ID {{ taobaoResult?.itemId }} 保存在本机的评价文字、查询历史和媒体来源索引？已下载的图片、视频及素材库记录会保留，不会删除或移动文件；原文件路径可能仍包含商品 ID。此操作无法恢复评价记录。</p>
              <div class="workspace-actions">
                <button class="back-button" type="button" :disabled="taobaoReviewDeleteBusy || taobaoQueryBusy || taobaoMediaBusyId !== null" @click="deleteTaobaoReviewHistory">
                  {{ taobaoReviewDeleteBusy ? "正在清除..." : "确认清除评价记录" }}
                </button>
                <button class="secondary-button" type="button" :disabled="taobaoReviewDeleteBusy" @click="cancelTaobaoReviewHistoryDeletion">
                  取消
                </button>
              </div>
            </div>
            <div class="review-history-list">
              <div v-for="entry in taobaoReviewHistory" :key="entry.id" class="review-history-row">
                <span class="review-history-status" :class="entry.status">{{ entry.status === 'failed' ? '失败' : entry.status === 'empty' ? '无评价' : '成功' }}</span>
                <span class="review-history-time">{{ entry.createdAt }}</span>
                <span>返回 {{ entry.returnedCount }} 条 · 新增 {{ entry.insertedCount }} 条</span>
                <span v-if="entry.errorMessage" class="review-history-error">{{ entry.errorMessage }}</span>
              </div>
            </div>
          </section>
          <div v-if="taobaoReviews.length" class="review-results" aria-live="polite">
            <article v-for="(review, index) in taobaoReviews" :key="`${review.item_id || taobaoResult?.itemId}-${index}`" class="review-card">
              <header class="review-card-header">
                <strong>匿名用户</strong>
                <span>{{ review.review_date || "时间未提供" }}</span>
              </header>
              <p v-if="review.sku_text" class="review-sku">规格：{{ review.sku_text }}</p>
              <p class="review-content">{{ review.review_word_content || "未提供文字评价" }}</p>
              <div class="review-media-counts">
                主评图片 {{ review.review_pic_path_list?.length ?? 0 }} 张 · 视频 {{ review.video_list?.video?.length ?? 0 }} 个
              </div>
              <div v-if="review.append" class="review-append">
                <strong>追加评价 <span v-if="review.append.interval_day">（{{ review.append.interval_day }} 天后）</span></strong>
                <p>{{ review.append.appended_word_content || "未提供追评文字" }}</p>
                <div class="review-media-counts">
                  追评图片 {{ review.append.review_pic_path_list?.length ?? 0 }} 张 · 视频 {{ review.append.video_list?.video?.length ?? 0 }} 个
                </div>
              </div>
            </article>
          </div>
          <section v-if="taobaoReviewMedia.length" class="review-media-section">
            <div class="review-section-heading">
              <div>
                <h2>评价媒体归档</h2>
                <p>仅下载通过域名、DNS、公网地址、HTTPS、文件类型和大小校验的媒体。不会自动发布。</p>
              </div>
              <span class="status-pill muted">{{ taobaoReviewMedia.filter(media => media.status === 'saved').length }} / {{ taobaoReviewMedia.length }} 已归档</span>
            </div>
            <div class="review-media-list">
              <div v-for="media in taobaoReviewMedia" :key="media.id" class="review-media-row">
                <div class="review-media-copy">
                  <strong>{{ mediaRoleLabel(media.mediaRole) }} · {{ media.mediaKind === 'video' ? '视频' : '图片' }}</strong>
                  <span>{{ mediaStatusLabel(media.status) }}<template v-if="media.relativePath"> · {{ media.relativePath }}</template></span>
                  <small>来源：{{ media.sourceHost }} · {{ media.rightsConfirmed ? '保存权限已确认' : '下载前需确认来源及保存权限' }}</small>
                  <small v-if="media.byteSize">{{ (media.byteSize / 1024 / 1024).toFixed(2) }} MB · {{ media.mimeType }}</small>
                  <small v-if="media.errorCode" class="review-history-error">{{ media.errorCode }}</small>
                </div>
                <button
                  v-if="media.status !== 'saved' && media.status !== 'blocked'"
                  class="secondary-button"
                  type="button"
                  :disabled="taobaoMediaBusyId !== null || media.status === 'downloading' || taobaoReviewDeletePending || taobaoReviewDeleteBusy"
                  @click="requestTaobaoMediaDownload(media)"
                >
                  {{ taobaoMediaBusyId === media.id || media.status === 'downloading' ? '处理中...' : media.status === 'failed' ? '重试下载' : '下载并归档' }}
                </button>
                <span v-else class="review-media-complete">{{ media.status === 'saved' ? '已保存' : '已拦截' }}</span>
              </div>
            </div>
          </section>
          <p class="taobao-connection-note">评价记录已保存到本地 SQLite。媒体默认只登记，不自动下载；你可以逐项下载，文件会写入当前素材目录并保留 SHA-256 校验值。素材版权状态默认未确认。</p>
        </section>
      </div>

      <div v-else-if="selected === 'tasks'" class="page-content subpage-content">
        <div class="subpage-heading">
          <div class="eyebrow">COLLECTION TASKS</div>
          <h1>采集任务</h1>
          <p>这里只展示本机真实记录的淘宝评价查询和媒体归档任务。其他平台尚未接入，不会生成模拟任务或虚假进度。</p>
        </div>
        <section class="task-center-card">
          <div class="task-center-toolbar">
            <div class="task-center-filters">
              <select v-model="collectionTaskPlatformFilter" aria-label="按平台筛选">
                <option value="all">全部平台</option>
                <option value="taobao">淘宝</option>
                <option value="tmall">天猫</option>
              </select>
              <select v-model="collectionTaskStatusFilter" aria-label="按任务状态筛选">
                <option value="all">全部状态</option>
                <option value="active">进行中 / 待处理</option>
                <option value="pending">待处理</option>
                <option value="failed">失败</option>
                <option value="completed">已完成</option>
                <option value="empty">无结果</option>
                <option value="blocked">安全拦截</option>
              </select>
              <input
                v-model="collectionTaskSearch"
                type="search"
                maxlength="64"
                placeholder="搜索商品 ID"
                aria-label="搜索商品 ID"
                @keyup.enter="loadCollectionTasks(true)"
              />
              <button class="secondary-button" type="button" :disabled="collectionTasksBusy" @click="loadCollectionTasks(true)">
                筛选
              </button>
            </div>
            <button class="back-button task-refresh-button" type="button" :disabled="collectionTasksBusy || !isDesktop" @click="loadCollectionTasks()">
              {{ collectionTasksBusy ? "正在刷新..." : "刷新任务" }}
            </button>
          </div>
          <div class="task-center-summary">
            <span>共 {{ collectionTaskTotal }} 条真实任务</span>
            <span>第 {{ collectionTaskPageNumber }} / {{ collectionTaskPageCount }} 页</span>
          </div>
          <p v-if="collectionTasksMessage" class="workspace-message" role="status">{{ collectionTasksMessage }}</p>
          <p v-if="collectionTasksError" class="workspace-warning" role="alert">{{ collectionTasksError }}</p>
          <div v-if="!isDesktop" class="task-center-empty">
            <strong>请在 Windows / macOS 桌面客户端查看任务</strong>
            <p>浏览器预览不会连接本地 SQLite，也不会展示模拟任务数据。</p>
          </div>
          <div v-else-if="collectionTasks.length" class="collection-task-list">
            <article v-for="task in collectionTasks" :key="task.id" class="collection-task-row">
              <div class="collection-task-main">
                <div class="collection-task-meta">
                  <span class="collection-task-type">{{ collectionTaskTypeLabel(task) }}</span>
                  <span class="collection-task-state" :class="collectionTaskStatusClass(task)">{{ collectionTaskStatusLabel(task) }}</span>
                  <span class="collection-task-platform">{{ task.platform === "tmall" ? "天猫" : "淘宝" }}</span>
                </div>
                <strong>商品 {{ task.productId }}</strong>
                <small>任务编号：{{ task.id }}</small>
                <small>创建：{{ collectionTaskTime(task.createdAt) }} · 更新：{{ collectionTaskTime(task.updatedAt) }}</small>
                <p v-if="task.errorMessage" class="collection-task-error">{{ task.errorMessage }}</p>
                <p v-else-if="task.taskType === 'review_query' && task.state === 'completed'" class="collection-task-detail">
                  返回 {{ task.returnedCount }} 条评价 · 新增 {{ task.insertedCount }} 条
                </p>
                <p v-else-if="task.taskType === 'review_query' && task.state === 'empty'" class="collection-task-detail">接口查询成功，但没有返回评价。</p>
                <p v-else-if="task.relativePath" class="collection-task-detail">归档文件：{{ task.relativePath }}</p>
                <button
                  v-if="task.state === 'completed' && task.taskType === 'media_download'"
                  class="collection-task-asset-link"
                  type="button"
                  @click="selectPage('assets')"
                >查看本地素材库</button>
                <small v-if="task.taskType === 'media_download' && task.sourceHost" class="collection-task-detail">
                  来源：{{ task.sourceHost }} · {{ task.rightsConfirmed ? "保存权限已确认" : "尚未确认保存权限" }}
                </small>
                <small v-if="task.errorCode" class="collection-task-code">错误代码：{{ task.errorCode }}</small>
              </div>
              <div class="collection-task-actions">
                <button
                  v-if="task.canRetry"
                  class="secondary-button"
                  type="button"
                  :disabled="collectionTaskActionId !== null || collectionTasksBusy || taobaoMediaBusyId !== null || taobaoReviewDeletePending || taobaoReviewDeleteBusy || pendingRightsMedia !== null || pendingRightsAsset !== null || rightsConfirmBusy"
                  @click="retryCollectionTask(task)"
                >
                  {{ collectionTaskActionId === task.id ? "处理中..." : task.requiresRightsConfirmation ? "确认权限并下载" : task.taskType === "review_query" ? "重新查询" : "重试下载" }}
                </button>
                <span v-else-if="task.state === 'running'" class="collection-task-action-muted">正在处理</span>
                <span v-else class="collection-task-action-muted">无需操作</span>
              </div>
            </article>
          </div>
          <div v-else-if="!collectionTasksBusy && isDesktop" class="task-center-empty">
            <strong>{{ collectionTaskSearch || collectionTaskStatusFilter !== "all" ? "没有符合条件的任务" : "还没有采集任务" }}</strong>
            <p>先到「淘宝评价」识别商品并查询评价；成功、无结果、失败及媒体下载记录都会自动出现在这里。</p>
            <button class="back-button" type="button" @click="selectPage('taobao')">前往淘宝评价</button>
          </div>
          <div v-if="isDesktop" class="task-center-pagination">
            <button class="secondary-button" type="button" :disabled="collectionTasksBusy || collectionTaskOffset === 0" @click="changeCollectionTaskPage(-1)">上一页</button>
            <span>{{ collectionTaskPageNumber }} / {{ collectionTaskPageCount }}</span>
            <button class="secondary-button" type="button" :disabled="collectionTasksBusy || collectionTaskPageNumber >= collectionTaskPageCount" @click="changeCollectionTaskPage(1)">下一页</button>
          </div>
        </section>
      </div>

      <div v-else-if="selected === 'publishing'" class="page-content subpage-content">
        <div class="subpage-heading">
          <div class="eyebrow">DOUYIN ADAPTER · POC</div>
          <h1>抖音账号</h1>
          <p>先完成账号登录与状态检查。当前没有开放自动发布；只有平台侧结果核验能力通过后，才会开放发布操作。</p>
        </div>
        <section class="workspace-settings-card">
          <div class="workspace-settings-header">
            <div>
              <h2>内置运行环境</h2>
              <p>Python、social-auto-upload 和 Patchright Chromium 必须来自安装包内经过校验的运行时，不会调用电脑上任意 PATH 中的 Python。</p>
            </div>
            <span class="status-pill" :class="douyinRuntime?.available ? 'current' : 'muted'">
              {{ douyinRuntime?.available ? "运行环境已验证" : "运行环境未就绪" }}
            </span>
          </div>
          <div v-if="douyinRuntime?.available" class="taobao-result" role="status">
            <strong>运行时版本</strong>
            <span>Python {{ douyinRuntime.pythonVersion }} · {{ douyinRuntime.browserVersion }}</span>
            <code>上游版本：{{ douyinRuntime.upstreamCommit }}</code>
          </div>
          <p v-else class="workspace-warning" role="status">
            {{ douyinRuntime?.reason || "请在桌面客户端检查内置运行环境。" }}
          </p>
          <div class="workspace-actions">
            <button class="secondary-button" type="button" :disabled="!isDesktop" @click="refreshDouyinRuntime">
              重新检查运行环境
            </button>
          </div>
        </section>

        <section class="workspace-settings-card">
          <div class="workspace-settings-header">
            <div>
              <h2>账号登录与检查</h2>
              <p>登录由你主动发起，浏览器以可见模式打开。账号 Cookie 只保存在该账号的本机私有目录，不会回传到界面或日志。</p>
            </div>
            <span class="status-pill" :class="douyinSidecarTask?.platformStatus === 'authenticated' ? 'current' : 'muted'">
              {{ douyinPlatformStatusLabel(douyinSidecarTask?.platformStatus ?? null) }}
            </span>
          </div>
          <label for="douyin-account-alias">本地账号别名</label>
          <input
            id="douyin-account-alias"
            v-model="douyinAccountAlias"
            type="text"
            maxlength="48"
            autocomplete="off"
            placeholder="例如 creator 或 shop-a"
            :disabled="douyinSidecarTaskActive || douyinSidecarBusy"
          />
          <p class="taobao-connection-note">别名仅用于区分本机账号目录，请勿填写手机号、真实姓名或其他个人身份信息。每个别名对应独立登录态。</p>
          <div class="workspace-actions">
            <button
              class="back-button"
              type="button"
              :disabled="!isDesktop || !douyinRuntime?.available || !douyinAccountAlias.trim() || douyinSidecarBusy || douyinSidecarTaskActive"
              @click="startDouyinLogin"
            >
              {{ douyinSidecarBusy ? "正在处理..." : "登录抖音账号" }}
            </button>
            <button
              class="secondary-button"
              type="button"
              :disabled="!isDesktop || !douyinRuntime?.available || !douyinAccountAlias.trim() || douyinSidecarBusy || douyinSidecarTaskActive"
              @click="checkDouyinLogin"
            >
              检查登录状态
            </button>
            <button
              class="secondary-button"
              type="button"
              :disabled="!isDesktop || douyinSidecarBusy"
              @click="refreshDouyinSidecarTask"
            >
              刷新任务
            </button>
            <button
              v-if="douyinSidecarTaskActive"
              class="secondary-button"
              type="button"
              :disabled="douyinSidecarBusy"
              @click="cancelDouyinTask"
            >
              停止任务
            </button>
          </div>
          <p v-if="douyinSidecarMessage" class="workspace-message" role="status">{{ douyinSidecarMessage }}</p>
          <p v-if="douyinSidecarError" class="workspace-warning" role="alert">{{ douyinSidecarError }}</p>
        </section>

        <section v-if="douyinSidecarTask" class="workspace-settings-card">
          <div class="workspace-settings-header">
            <div>
              <h2>最近一次任务</h2>
              <p>{{ douyinSidecarTask.operation }} · 账号 {{ douyinSidecarTask.accountAlias }}</p>
            </div>
            <span class="status-pill" :class="douyinSidecarTask.state === 'ready' ? 'current' : 'muted'">
              {{ douyinTaskStateLabel(douyinSidecarTask.state) }}
            </span>
          </div>
          <p>{{ douyinSidecarTask.message }}</p>
          <p v-if="douyinSidecarTask.exitCode !== null" class="taobao-connection-note">
            进程退出码：{{ douyinSidecarTask.exitCode }} · {{ douyinPlatformStatusLabel(douyinSidecarTask.platformStatus) }}
          </p>
          <pre v-if="douyinSidecarTask.outputPreview" class="module-placeholder">{{ douyinSidecarTask.outputPreview }}</pre>
        </section>

        <section class="workspace-settings-card">
          <h2>当前开放范围</h2>
          <p>本阶段只提供抖音登录与只读状态检查。发布、自动重试和批量代发均未开放，避免在无法核验平台最终作品状态时误报成功或重复提交。</p>
          <p class="workspace-warning">小红书继续关闭：其上游签名服务尚未完成隔离和验收。不得通过固定 localhost 端口或旧 Web 后端绕过此限制。</p>
        </section>
      </div>

      <div v-else-if="selected === 'settings'" class="page-content subpage-content">
        <div class="subpage-heading">
          <div class="eyebrow">APPLICATION SETTINGS</div>
          <h1>设置</h1>
          <p>管理本地素材保存位置。平台凭证会单独保存在操作系统安全凭证库中。</p>
        </div>
        <section class="workspace-settings-card">
          <div class="workspace-settings-header">
            <div>
              <h2>素材保存位置</h2>
              <p>评价图片、视频和导出文件会保存在这个文件夹中。</p>
            </div>
            <span class="status-pill" :class="workspaceCustom ? 'current' : 'muted'">
              {{ workspaceCustom ? "自定义目录" : "默认目录" }}
            </span>
          </div>
          <div class="workspace-path">{{ workspaceDir || "正在读取本地目录..." }}</div>
          <p v-if="workspaceWarning" class="workspace-warning">{{ workspaceWarning }}</p>
          <p v-if="workspaceMessage" class="workspace-message">{{ workspaceMessage }}</p>
          <div class="workspace-actions">
            <button class="back-button" type="button" :disabled="!isDesktop" @click="chooseWorkspaceDirectory">
              选择目录
            </button>
            <button
              class="secondary-button"
              type="button"
              :disabled="!isDesktop || (!workspaceCustom && !workspaceWarning)"
              @click="resetWorkspaceDirectory"
            >
              恢复默认
            </button>
          </div>
        </section>
        <section class="workspace-settings-card credential-settings-card">
          <div class="workspace-settings-header">
            <div>
              <h2>淘宝开放平台凭证</h2>
              <p>用于官方商品评价接口。请使用开放平台控制台分配的 AppKey、AppSecret 和 source。</p>
            </div>
            <span class="status-pill" :class="taobaoCredentialStatus === '三项配置齐全' ? 'current' : 'muted'">
              {{ taobaoCredentialStatus }}
            </span>
          </div>
          <form class="credential-form" @submit.prevent="saveTaobaoCredentials">
            <label for="taobao-app-key">AppKey</label>
            <input id="taobao-app-key" v-model="taobaoAppKey" autocomplete="off" placeholder="输入淘宝开放平台 AppKey" />
            <label for="taobao-app-secret">AppSecret</label>
            <input id="taobao-app-secret" v-model="taobaoAppSecret" type="password" autocomplete="new-password" placeholder="输入 AppSecret；保存后会清空" />
            <label for="taobao-source">source（接口管理员分配）</label>
            <input id="taobao-source" v-model="taobaoSource" autocomplete="off" placeholder="输入管理员分配的 source" />
            <div class="workspace-actions">
              <button class="back-button" type="submit" :disabled="!isDesktop || taobaoCredentialBusy || taobaoCredentialDeletePending">
                {{ taobaoCredentialBusy ? "正在保存..." : "安全保存凭证" }}
              </button>
              <button class="secondary-button" type="button" :disabled="!isDesktop || taobaoCredentialBusy" @click="refreshTaobaoCredentials">
                检查配置状态
              </button>
              <button class="secondary-button" type="button" :disabled="!isDesktop || taobaoCredentialBusy || taobaoCredentialDeletePending" @click="taobaoCredentialDeletePending = true">
                删除本机凭证
              </button>
            </div>
            <div v-if="taobaoCredentialDeletePending" class="workspace-message" role="alert">
              确认删除本机保存的 AppKey、AppSecret 和 source？删除后需要重新录入才能查询。
              <div class="workspace-actions">
                <button class="back-button" type="button" :disabled="taobaoCredentialBusy" @click="deleteTaobaoCredentials">
                  {{ taobaoCredentialBusy ? "正在删除..." : "确认删除" }}
                </button>
                <button class="secondary-button" type="button" :disabled="taobaoCredentialBusy" @click="taobaoCredentialDeletePending = false">
                  取消
                </button>
              </div>
            </div>
          </form>
          <p v-if="taobaoCredentialMessage" class="workspace-message" role="status">{{ taobaoCredentialMessage }}</p>
          <p class="taobao-connection-note">凭证只写入 Windows Credential Manager 或 macOS Keychain。界面不会读取或回显已保存的 AppSecret；当前检查仅确认三项是否存在，不代表真实 API 已连通。</p>
        </section>
      </div>

      <div v-else-if="selected === 'assets'" class="page-content subpage-content">
        <div class="subpage-heading">
          <h1>本地素材库</h1>
          <p>查看已归档的淘宝评价媒体。所有素材的版权确认状态单独记录，未确认素材不会自动发布。</p>
        </div>
        <section class="workspace-settings-card asset-library-card">
          <div class="review-section-heading">
            <div>
              <h2>已归档素材</h2>
              <p>{{ taobaoArchivedAssets.length }} 个淘宝媒体文件 · 保存于当前工作空间</p>
            </div>
            <button class="secondary-button" type="button" :disabled="taobaoAssetsBusy" @click="loadTaobaoArchivedAssets">
              {{ taobaoAssetsBusy ? "正在刷新..." : "刷新素材库" }}
            </button>
          </div>
          <p v-if="taobaoAssetsError" class="workspace-warning" role="alert">{{ taobaoAssetsError }}</p>
          <div v-if="taobaoArchivedAssets.length" class="asset-library-list">
            <article v-for="asset in taobaoArchivedAssets" :key="asset.id" class="asset-library-row">
              <div class="asset-library-icon">{{ asset.mediaType === 'video' ? '▶' : '▧' }}</div>
              <div class="asset-library-main">
                <strong>{{ asset.platform === 'tmall' ? '天猫' : '淘宝' }} · {{ asset.mediaType === 'video' ? '视频素材' : '图片素材' }} · 商品 {{ asset.itemId || '未知' }}</strong>
                <span>{{ asset.relativePath }}</span>
                <small>{{ asset.mimeType || '类型未知' }} · {{ (asset.byteSize / 1024 / 1024).toFixed(2) }} MB · {{ asset.createdAt }}</small>
                <code>SHA-256：{{ asset.sha256 }}</code>
              </div>
              <div class="asset-library-status">
                <span class="rights-pill" :class="asset.rightsConfirmed ? 'confirmed' : 'unconfirmed'">
                  {{ asset.rightsConfirmed ? '保存权限已确认' : '保存权限待确认' }}
                </span>
                <button
                  v-if="!asset.rightsConfirmed && asset.integrityStatus !== 'missing' && asset.integrityStatus !== 'corrupt'"
                  class="secondary-button asset-rights-button"
                  type="button"
                  @click="requestArchivedAssetRightsConfirmation(asset)"
                >确认保存权限</button>
                <span class="integrity-pill" :class="asset.integrityStatus">
                  {{ asset.integrityStatus === 'pending' ? '待校验' : asset.integrityStatus === 'verified' ? '文件完整' : asset.integrityStatus === 'missing' ? '文件缺失' : '文件损坏' }}
                </span>
              </div>
            </article>
          </div>
          <div v-else-if="!taobaoAssetsBusy" class="asset-library-empty">
            <span>▧</span>
            <strong>还没有归档素材</strong>
            <p>先到「淘宝评价」识别商品并查询评价，再选择需要保存的图片或视频。</p>
            <button class="back-button" type="button" @click="selectPage('taobao')">前往淘宝评价</button>
          </div>
        </section>
      </div>

      <div v-else class="page-content subpage-content">
        <div class="subpage-heading">
          <div class="eyebrow">WORKSPACE MODULE</div>
          <h1>{{ pageInfo?.title }}</h1>
          <p>{{ pageInfo?.description }}</p>
        </div>
        <div class="module-placeholder">
          <div class="placeholder-symbol">◈</div>
          <span class="status-pill muted">{{ pageInfo?.status }}</span>
          <h2>这个模块正在按阶段建设</h2>
          <p>先完成接口验证、权限边界和验收用例，再开放实际操作，避免出现无法交付的空功能。</p>
          <button class="back-button" type="button" @click="selected = 'overview'">返回工作总览</button>
        </div>
      </div>
    </main>
    <div
      v-if="pendingRightsMedia || pendingRightsAsset"
      class="rights-confirm-backdrop"
      role="presentation"
      @click.self="closeRightsConfirmation"
    >
      <section class="rights-confirm-dialog" role="dialog" aria-modal="true" aria-labelledby="rights-confirm-title">
        <div class="rights-confirm-eyebrow">SOURCE &amp; RIGHTS CHECK</div>
        <h2 id="rights-confirm-title">确认素材来源与保存权限</h2>
        <p class="rights-confirm-intro">下载或确认已有素材前，请核实来源和你对该内容的合法保存依据。</p>
        <dl class="rights-confirm-details">
          <div>
            <dt>平台</dt>
            <dd>{{ pendingRightsMedia?.platform === 'tmall' || pendingRightsAsset?.platform === 'tmall' || taobaoResult?.platform === 'tmall' ? '天猫' : '淘宝' }}</dd>
          </div>
          <div>
            <dt>商品 ID</dt>
            <dd>{{ pendingRightsMedia?.itemId || taobaoResult?.itemId || pendingRightsAsset?.itemId || '本地历史素材' }}</dd>
          </div>
          <div>
            <dt>素材类型</dt>
            <dd>{{ pendingRightsMedia ? mediaRoleLabel(pendingRightsMedia.mediaRole) : pendingRightsAsset?.mediaRole || '评价媒体' }} · {{ (pendingRightsMedia?.mediaKind || pendingRightsAsset?.mediaType) === 'video' ? '视频' : '图片' }}</dd>
          </div>
          <div>
            <dt>来源域名</dt>
            <dd>{{ pendingRightsMedia?.sourceHost || pendingRightsAsset?.sourceHost || '未知来源' }}</dd>
          </div>
        </dl>
        <label class="rights-confirm-checkbox">
          <input v-model="rightsConfirmChecked" type="checkbox" />
          <span>我已核实上述来源，并确认具有合法依据保存该素材。</span>
        </label>
        <p class="rights-confirm-warning">此确认仅记录你的保存权限声明，不代表平台授予版权，也不自动授权商业使用、公开传播或再次发布。涉及他人肖像、隐私或受保护内容时，请先取得必要授权。</p>
        <p v-if="rightsConfirmError" class="workspace-warning" role="alert">{{ rightsConfirmError }}</p>
        <div class="rights-confirm-actions">
          <button class="secondary-button" type="button" :disabled="rightsConfirmBusy" @click="closeRightsConfirmation">取消</button>
          <button class="back-button" type="button" :disabled="!rightsConfirmChecked || rightsConfirmBusy" @click="confirmRightsAndContinue">
            {{ rightsConfirmBusy ? '正在保存确认...' : pendingRightsMedia ? '确认并下载' : '确认保存权限' }}
          </button>
        </div>
      </section>
    </div>
  </div>
</template>
