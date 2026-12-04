<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { parseTaobaoItem, type TaobaoItem } from "./domain/taobao-item.mjs";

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
type WorkbenchTask = {
  id: string;
  kind: "review_query" | "media_download";
  platform: "taobao" | "tmall" | string;
  itemId: string;
  status: string;
  createdAt: string;
  updatedAt: string;
  errorCode: string | null;
  errorMessage: string | null;
  returnedCount: number | null;
  insertedCount: number | null;
  mediaId: number | null;
  reviewId: number | null;
  mediaRole: string | null;
  mediaKind: string | null;
  relativePath: string | null;
  byteSize: number | null;
  mimeType: string | null;
  sourceHost: string | null;
  rightsConfirmed: boolean | null;
};
type WorkbenchTaskPage = { tasks: WorkbenchTask[]; total: number; limit: number; offset: number };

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
const workbenchTasks = ref<WorkbenchTask[]>([]);
const workbenchTasksTotal = ref(0);
const workbenchTasksLoading = ref(false);
const workbenchTasksLoadingMore = ref(false);
const workbenchTasksError = ref("");
const workbenchTaskMessage = ref("");
const workbenchTaskSearch = ref("");
const workbenchTaskStatusFilter = ref("all");
const workbenchTaskPlatformFilter = ref("all");
const workbenchTaskActionId = ref<string | null>(null);
const workbenchTaskPageSize = 50;
const taobaoQueryBusy = ref(false);
const taobaoQueryMessage = ref("");
const taobaoQueryError = ref("");
const pendingRightsMedia = ref<TaobaoReviewMedia | null>(null);
const pendingRightsAsset = ref<TaobaoArchivedAsset | null>(null);
const rightsConfirmChecked = ref(false);
const rightsConfirmBusy = ref(false);
const rightsConfirmError = ref("");

function requestTaobaoMediaDownload(media: TaobaoReviewMedia) {
  if (
    taobaoQueryBusy.value ||
    workbenchTaskActionId.value !== null ||
    taobaoReviewDeletePending.value ||
    taobaoReviewDeleteBusy.value
  ) return;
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

async function loadWorkbenchTasks(reset = true) {
  if (!isDesktop.value) return;
  if (reset ? workbenchTasksLoading.value : workbenchTasksLoadingMore.value) return;
  if (!reset && workbenchTasks.value.length >= workbenchTasksTotal.value) return;

  const offset = reset ? 0 : workbenchTasks.value.length;
  if (reset) {
    workbenchTasksLoading.value = true;
    workbenchTaskMessage.value = "";
    workbenchTasksError.value = "";
  } else {
    workbenchTasksLoadingMore.value = true;
    workbenchTasksError.value = "";
  }

  try {
    const page = await invoke<WorkbenchTaskPage>("list_workbench_tasks", {
      statusFilter: workbenchTaskStatusFilter.value,
      platformFilter: workbenchTaskPlatformFilter.value,
      search: workbenchTaskSearch.value.trim() || null,
      limit: workbenchTaskPageSize,
      offset,
    });
    if (reset) {
      workbenchTasks.value = page.tasks;
    } else {
      const existing = new Set(workbenchTasks.value.map((task) => task.id));
      workbenchTasks.value.push(...page.tasks.filter((task) => !existing.has(task.id)));
    }
    workbenchTasksTotal.value = page.total;
  } catch {
    workbenchTasksError.value = "读取本地任务失败，请检查数据库状态后重试。";
  } finally {
    workbenchTasksLoading.value = false;
    workbenchTasksLoadingMore.value = false;
  }
}

function workbenchTaskTypeLabel(task: WorkbenchTask) {
  return task.kind === "review_query" ? "评价查询" : "媒体下载";
}

function workbenchTaskPlatformLabel(platform: string) {
  return platform === "tmall" ? "天猫" : platform === "taobao" ? "淘宝" : platform;
}

function workbenchTaskStatusLabel(task: WorkbenchTask) {
  if (task.kind === "review_query") {
    return task.status === "success" ? "查询完成" : task.status === "empty" ? "无评价结果" : "查询失败";
  }
  const labels: Record<string, string> = {
    pending: "待下载",
    downloading: "下载中",
    saved: "已归档",
    failed: "下载失败",
    blocked: "安全拦截",
  };
  return labels[task.status] ?? "状态未知";
}

function workbenchTaskCanRetry(task: WorkbenchTask) {
  if (task.kind === "review_query") return task.status === "failed";
  return task.kind === "media_download"
    && (task.status === "pending" || task.status === "failed")
    && task.mediaId !== null;
}

function workbenchTaskMedia(task: WorkbenchTask): TaobaoReviewMedia | null {
  if (task.kind !== "media_download" || task.mediaId === null || task.reviewId === null) return null;
  return {
    id: task.mediaId,
    reviewId: task.reviewId,
    mediaRole: task.mediaRole || "review_image",
    mediaKind: task.mediaKind || "image",
    status: task.status,
    relativePath: task.relativePath,
    byteSize: task.byteSize,
    mimeType: task.mimeType,
    errorCode: task.errorCode,
    sourceHost: task.sourceHost || "未知来源",
    rightsConfirmed: task.rightsConfirmed === true,
    itemId: task.itemId,
    platform: task.platform,
  };
}

function workbenchTaskItemInput(task: WorkbenchTask) {
  const itemId = encodeURIComponent(task.itemId);
  return task.platform === "tmall"
    ? "https://detail.tmall.com/item.htm?id=" + itemId
    : "https://item.taobao.com/item.htm?id=" + itemId;
}

async function openWorkbenchTaskItem(task: WorkbenchTask) {
  if (!isDesktop.value || !task.itemId || taobaoQueryBusy.value || taobaoMediaBusyId.value !== null) return;
  clearTaobaoResult();
  taobaoInput.value = workbenchTaskItemInput(task);
  selected.value = "taobao";
  await recognizeTaobaoItem();
}

async function retryWorkbenchTask(task: WorkbenchTask) {
  if (
    !isDesktop.value ||
    workbenchTaskActionId.value !== null ||
    taobaoQueryBusy.value ||
    taobaoMediaBusyId.value !== null ||
    taobaoReviewDeletePending.value ||
    taobaoReviewDeleteBusy.value
  ) return;
  if (task.kind === "media_download") {
    const media = workbenchTaskMedia(task);
    if (!media || !workbenchTaskCanRetry(task)) return;
    requestTaobaoMediaDownload(media);
    return;
  }
  if (task.kind !== "review_query" || task.status !== "failed" || !task.itemId) return;

  workbenchTaskActionId.value = task.id;
  taobaoQueryBusy.value = true;
  workbenchTaskMessage.value = "";
  workbenchTasksError.value = "";
  try {
    const itemInput = workbenchTaskItemInput(task);
    await invoke<TaobaoReviewQuerySummary>("fetch_taobao_reviews", { itemInput });
    await loadWorkbenchTasks(true);
    workbenchTaskMessage.value = "已重新查询。新结果已写入本地任务记录。";
  } catch {
    await loadWorkbenchTasks(true);
    workbenchTasksError.value = "重新查询失败。请检查淘宝开放平台凭证及接口状态后重试。";
  } finally {
    taobaoQueryBusy.value = false;
    workbenchTaskActionId.value = null;
  }
}

function selectPage(pageId: string) {
  selected.value = pageId;
  if (pageId === "tasks") {
    void loadWorkbenchTasks(true);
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
    await loadWorkbenchTasks(true);
    if (selected.value === "tasks") workbenchTaskMessage.value = result.message;
  } catch (error) {
    const message = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "媒体下载失败，请稍后重试。";
    await loadTaobaoReviewSnapshot();
    await loadWorkbenchTasks(true);
    if (selected.value === "tasks") {
      workbenchTasksError.value = "媒体下载失败，请检查保存权限和素材来源后重试。";
    } else {
      taobaoQueryError.value = message;
    }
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
    description: "查看任务进度、失败原因、重试记录和文件完整性。",
    status: "基础能力待实现",
  },
  publishing: {
    title: "内容发布",
    description: "接入抖音官方发布能力。每次发布前都由你检查账号、素材和文案。",
    status: "P3 · 官方接口待接入",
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
              <div class="workflow-meta"><span>04 / 内容发布</span><span class="status-pill muted">后续接入</span></div>
              <h3>官方发布</h3>
              <p>接入抖音开放平台，发布前由你确认每一项内容。</p>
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

      <div v-else-if="selected === 'tasks'" class="page-content subpage-content task-center-page">
        <div class="subpage-heading">
          <div class="eyebrow">LOCAL TASK HISTORY</div>
          <h1>采集任务</h1>
          <p>查看本机真实执行过的评价查询和媒体归档记录。当前仅展示已接入的淘宝、天猫流程。</p>
        </div>
        <section class="workspace-settings-card task-center-card">
          <div class="review-section-heading">
            <div>
              <h2>任务记录</h2>
              <p>共 {{ workbenchTasksTotal }} 条 · 每页最多 {{ workbenchTaskPageSize }} 条</p>
            </div>
            <button
              class="secondary-button"
              type="button"
              :disabled="!isDesktop || workbenchTasksLoading || workbenchTasksLoadingMore"
              @click="loadWorkbenchTasks(true)"
            >
              {{ workbenchTasksLoading ? "正在刷新..." : "刷新任务" }}
            </button>
          </div>

          <div class="task-filter-bar">
            <input
              v-model="workbenchTaskSearch"
              type="search"
              maxlength="128"
              :disabled="!isDesktop || workbenchTasksLoading || workbenchTasksLoadingMore"
              placeholder="按商品 ID 搜索"
              aria-label="按商品 ID 搜索任务"
              @keyup.enter="loadWorkbenchTasks(true)"
            />
            <select v-model="workbenchTaskStatusFilter" :disabled="!isDesktop || workbenchTasksLoading || workbenchTasksLoadingMore" aria-label="任务状态筛选" @change="loadWorkbenchTasks(true)">
              <option value="all">全部状态</option>
              <option value="running">进行中</option>
              <option value="pending">待下载</option>
              <option value="failed">失败</option>
              <option value="blocked">安全拦截</option>
              <option value="completed">已完成</option>
            </select>
            <select v-model="workbenchTaskPlatformFilter" :disabled="!isDesktop || workbenchTasksLoading || workbenchTasksLoadingMore" aria-label="平台筛选" @change="loadWorkbenchTasks(true)">
              <option value="all">全部平台</option>
              <option value="taobao">淘宝</option>
              <option value="tmall">天猫</option>
            </select>
            <button
              class="back-button"
              type="button"
              :disabled="!isDesktop || workbenchTasksLoading || workbenchTasksLoadingMore"
              @click="loadWorkbenchTasks(true)"
            >筛选</button>
          </div>

          <p v-if="workbenchTaskMessage" class="workspace-message" role="status">{{ workbenchTaskMessage }}</p>
          <p v-if="workbenchTasksError" class="workspace-warning" role="alert">{{ workbenchTasksError }}</p>

          <div v-if="!isDesktop" class="task-center-empty">
            <strong>任务记录仅在桌面版可用</strong>
            <p>本地任务数据保存在这台设备的 SQLite 数据库中。</p>
          </div>
          <div v-else-if="workbenchTasksLoading && workbenchTasks.length === 0" class="task-center-empty" role="status">
            <strong>正在读取本地任务...</strong>
          </div>
          <div v-else-if="workbenchTasks.length" class="task-list">
            <article v-for="task in workbenchTasks" :key="task.id" class="task-row">
              <div class="task-row-main">
                <div class="task-row-heading">
                  <div class="task-row-title">
                    <strong>{{ workbenchTaskTypeLabel(task) }}</strong>
                    <span>{{ workbenchTaskPlatformLabel(task.platform) }} · 商品 {{ task.itemId || "未知" }}</span>
                  </div>
                  <span class="task-status-pill" :class="'status-' + task.status">
                    {{ workbenchTaskStatusLabel(task) }}
                  </span>
                </div>
                <div class="task-row-meta">
                  <span>创建于 {{ task.createdAt }}</span>
                  <span v-if="task.kind === 'review_query'">
                    返回 {{ task.returnedCount ?? 0 }} 条 · 新增 {{ task.insertedCount ?? 0 }} 条
                  </span>
                  <span v-else>{{ task.mediaKind === "video" ? "视频" : "图片" }} · {{ task.mediaRole ? mediaRoleLabel(task.mediaRole) : "评价媒体" }}</span>
                  <span v-if="task.sourceHost">来源 {{ task.sourceHost }}</span>
                </div>
                <p v-if="task.errorMessage" class="task-row-error">{{ task.errorMessage }}</p>
                <details class="task-row-details">
                  <summary>查看任务详情</summary>
                  <dl>
                    <div><dt>任务编号</dt><dd><code>{{ task.id }}</code></dd></div>
                    <div><dt>最近更新</dt><dd>{{ task.updatedAt }}</dd></div>
                    <div v-if="task.kind === 'media_download'"><dt>保存权限</dt><dd>{{ task.rightsConfirmed ? "已确认" : "待确认" }}</dd></div>
                    <div v-if="task.relativePath"><dt>归档路径</dt><dd><code>{{ task.relativePath }}</code></dd></div>
                    <div v-if="task.byteSize !== null"><dt>文件大小</dt><dd>{{ (task.byteSize / 1024 / 1024).toFixed(2) }} MB</dd></div>
                    <div v-if="task.mimeType"><dt>文件类型</dt><dd>{{ task.mimeType }}</dd></div>
                    <div v-if="task.errorCode"><dt>错误代码</dt><dd><code>{{ task.errorCode }}</code></dd></div>
                  </dl>
                </details>
              </div>
              <div class="task-row-actions">
                <button
                  v-if="task.kind === 'review_query' && task.itemId"
                  class="secondary-button"
                  type="button"
                  :disabled="!isDesktop || workbenchTasksLoading || workbenchTasksLoadingMore || workbenchTaskActionId !== null || taobaoQueryBusy || taobaoMediaBusyId !== null || taobaoReviewDeletePending || taobaoReviewDeleteBusy"
                  @click="openWorkbenchTaskItem(task)"
                >查看评价</button>
                <button
                  v-if="task.kind === 'media_download' && task.status === 'saved'"
                  class="secondary-button"
                  type="button"
                  :disabled="taobaoAssetsBusy"
                  @click="selectPage('assets')"
                >查看素材库</button>
                <button
                  v-if="workbenchTaskCanRetry(task)"
                  class="secondary-button"
                  type="button"
                  :disabled="!isDesktop || workbenchTasksLoading || workbenchTasksLoadingMore || workbenchTaskActionId !== null || taobaoQueryBusy || taobaoMediaBusyId !== null || taobaoReviewDeletePending || taobaoReviewDeleteBusy"
                  @click="retryWorkbenchTask(task)"
                >
                  {{ workbenchTaskActionId === task.id || (task.mediaId !== null && taobaoMediaBusyId === task.mediaId) ? "处理中..." : task.kind === "review_query" ? "重新查询" : task.status === "pending" ? "下载并归档" : "重试下载" }}
                </button>
              </div>
            </article>
          </div>
          <div v-else-if="!workbenchTasksLoading" class="task-center-empty">
            <strong>{{ workbenchTaskSearch || workbenchTaskStatusFilter !== "all" || workbenchTaskPlatformFilter !== "all" ? "没有符合条件的任务" : "还没有任务记录" }}</strong>
            <p>先到「淘宝评价」识别商品并查询评价，任务记录会自动出现在这里。媒体下载前仍需逐项确认保存权限。</p>
            <button class="back-button" type="button" @click="selectPage('taobao')">前往淘宝评价</button>
          </div>

          <div v-if="workbenchTasks.length < workbenchTasksTotal" class="task-load-more">
            <button
              class="secondary-button"
              type="button"
              :disabled="workbenchTasksLoadingMore || workbenchTasksLoading"
              @click="loadWorkbenchTasks(false)"
            >
              {{ workbenchTasksLoadingMore ? "正在加载..." : "加载更多任务" }}
            </button>
            <span>已显示 {{ workbenchTasks.length }} / {{ workbenchTasksTotal }}</span>
          </div>
        </section>
        <p class="task-center-note">任务记录来自本机 SQLite，不包含模拟任务或虚构进度。当前未接入 1688、抖音、小红书等平台任务；媒体任务受来源校验和保存权限确认约束。</p>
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
            <dd>{{ (pendingRightsMedia?.platform || pendingRightsAsset?.platform || taobaoResult?.platform) === 'tmall' ? '天猫' : '淘宝' }}</dd>
          </div>
          <div>
            <dt>商品 ID</dt>
            <dd>{{ pendingRightsMedia?.itemId || pendingRightsAsset?.itemId || taobaoResult?.itemId || '本地历史素材' }}</dd>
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
