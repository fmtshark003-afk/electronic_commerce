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
type TaobaoReview = { item_id?: string | null; sku_text?: string | null; review_word_content?: string | null; user_nick?: string | null; head_pic_url?: string | null; review_date?: string | null; review_pic_path_list?: string[] | null; append?: TaobaoReviewAppend | null; video_list?: TaobaoReviewVideoList };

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
const taobaoReviews = ref<TaobaoReview[]>([]);
const taobaoQueryBusy = ref(false);
const taobaoQueryMessage = ref("");
const taobaoQueryError = ref("");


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

async function saveTaobaoCredentials() {
  if (!isDesktop.value || taobaoCredentialBusy.value) return;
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
  taobaoQueryMessage.value = "";
  taobaoQueryError.value = "";
}

async function recognizeTaobaoItem() {
  clearTaobaoResult();
  try {
    taobaoResult.value = isDesktop.value
      ? await invoke<TaobaoItem>("validate_taobao_item_input", { input: taobaoInput.value })
      : parseTaobaoItem(taobaoInput.value);
  } catch (error) {
    taobaoError.value = error instanceof Error ? error.message : typeof error === "string" ? error : "无法识别商品链接";
  }
}


async function queryTaobaoReviews() {
  if (!isDesktop.value || taobaoQueryBusy.value) return;
  taobaoQueryError.value = "";
  taobaoQueryMessage.value = "";
  if (!taobaoResult.value) {
    await recognizeTaobaoItem();
    if (!taobaoResult.value) return;
  }

  taobaoQueryBusy.value = true;
  try {
    const reviews = await invoke<TaobaoReview[]>("fetch_taobao_reviews", {
      itemInput: taobaoInput.value,
    });
    taobaoReviews.value = reviews;
    taobaoQueryMessage.value = reviews.length
      ? `查询成功，返回 ${reviews.length} 条评价。`
      : "接口调用成功，但当前商品没有返回评价。";
  } catch (error) {
    taobaoQueryError.value = error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "评价查询失败，请检查凭证、source 和网络后重试。";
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
    description: "统一管理本机素材、来源、文件校验信息和授权记录。",
    status: "基础能力待实现",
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
            @click="selected = item.id"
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

            <button class="workflow-card featured" type="button" @click="selected = 'taobao'">
              <div class="workflow-icon taobao-icon">▤</div>
              <div class="workflow-meta"><span>02 / 评价素材</span><span class="status-pill current">当前优先</span></div>
              <h3>淘宝评价</h3>
              <p>查询评价、追评及媒体信息，整理有权使用的素材。</p>
              <span class="card-link">查看 POC <b>→</b></span>
            </button>

            <button class="workflow-card" type="button" @click="selected = 'assets'">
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
            <input id="taobao-item-input" v-model="taobaoInput" type="text" maxlength="4096"
              placeholder="https://item.taobao.com/item.htm?id=..." autocomplete="off"
              @input="clearTaobaoResult" aria-describedby="taobao-input-help" :aria-invalid="!!taobaoError" />
            <p id="taobao-input-help">支持完整商品详情链接或纯数字 ID。暂不支持短链接。</p>
            <div class="workspace-actions">
              <button class="back-button" type="submit" :disabled="!taobaoInput.trim()">识别商品</button>
              <button class="secondary-button" type="button" @click="taobaoInput = ''; clearTaobaoResult()">清空</button>
            </div>
          </form>
          <p v-if="taobaoError" class="workspace-warning" role="alert">{{ taobaoError }}</p>
          <div v-if="taobaoResult" class="taobao-result" role="status">
            <strong>已识别商品 ID</strong>
            <code>{{ taobaoResult.itemId }}</code>
            <span>{{ taobaoResult.platform === 'taobao' ? '淘宝' : taobaoResult.platform === 'tmall' ? '天猫' : '平台待确认' }}</span>
          </div>
          <div class="workspace-actions review-query-actions">
            <button class="back-button" type="button" :disabled="!isDesktop || !taobaoResult || taobaoQueryBusy" @click="queryTaobaoReviews">
              {{ taobaoQueryBusy ? "正在查询..." : "查询商品评价" }}
            </button>
          </div>
          <p v-if="taobaoQueryMessage" class="workspace-message" role="status">{{ taobaoQueryMessage }}</p>
          <p v-if="taobaoQueryError" class="workspace-warning" role="alert">{{ taobaoQueryError }}</p>
          <div v-if="taobaoReviews.length" class="review-results" aria-live="polite">
            <article v-for="(review, index) in taobaoReviews" :key="`${review.item_id || taobaoResult?.itemId}-${index}`" class="review-card">
              <header class="review-card-header">
                <strong>{{ review.user_nick || "匿名用户" }}</strong>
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
          <p class="taobao-connection-note">目前已接入官方评价查询并展示主评、追评和媒体数量；图片/视频下载及本地归档将在下一阶段完成，不会自动抓取或转存媒体。</p>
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
              <button class="back-button" type="submit" :disabled="!isDesktop || taobaoCredentialBusy">
                {{ taobaoCredentialBusy ? "正在保存..." : "安全保存凭证" }}
              </button>
              <button class="secondary-button" type="button" :disabled="!isDesktop || taobaoCredentialBusy" @click="refreshTaobaoCredentials">
                检查配置状态
              </button>
            </div>
          </form>
          <p v-if="taobaoCredentialMessage" class="workspace-message" role="status">{{ taobaoCredentialMessage }}</p>
          <p class="taobao-connection-note">凭证只写入 Windows Credential Manager 或 macOS Keychain。界面不会读取或回显已保存的 AppSecret；当前检查仅确认三项是否存在，不代表真实 API 已连通。</p>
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
  </div>
</template>
