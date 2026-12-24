//! 引擎：把「房间订阅 + 弹幕客户端 + 房间状态 + 历史 + TTS + 登录 + 发送」
//! 组装成一个可被 HTTP/WS 面板、Tauri 壳、OBS 页面共同消费的对象。
//!
//! Engine 是 Clone 的（内部 Arc），可以随意 clone 进后台任务。

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::{Mutex, RwLock, Semaphore, broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use crate::client::{ClientEvent, DanmakuClient, now_millis};
use crate::config::{self, AppConfig, SEND_MAX_LENGTH, TtsProvider};
use crate::emoticon;
use crate::error::{Error, Result};
use crate::history::{ExportFormat, HistoryStore};
use crate::http::HttpClient;
use crate::live;
use crate::login::{self, Profile, QrPoll, QrSession};
use crate::manage;
use crate::model::{ChatEmoticon, Event, LiveEvent, User};
use crate::room::{self, AudienceInfo, AudienceMember, RoomInfo};
use crate::sender::{self, Credentials};
use crate::tts::{self, TtsHandle, TtsJob};

/// 一个房间的实时状态。
#[derive(Debug, Clone, Serialize)]
pub struct RoomState {
    #[serde(flatten)]
    pub info: RoomInfo,
    /// 高能榜在线人数
    pub online: Option<u64>,
    /// 官方缩写的在线人数文本（如 13万+）
    pub online_text: String,
    /// 弹幕 WebSocket 是否已连上
    pub connected: bool,
    /// 状态说明（未开播 / 连接中断原因等）
    pub status: String,
    pub message_count: u64,
    pub last_event_at: Option<i64>,
    pub error: Option<String>,
}

impl RoomState {
    fn new(info: RoomInfo) -> Self {
        let status = info.status_text().to_string();
        Self {
            info,
            online: None,
            online_text: String::new(),
            connected: false,
            status,
            message_count: 0,
            last_event_at: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LoginState {
    pub logged_in: bool,
    pub uid: u64,
    pub uname: String,
    pub face: String,
}

/// 给前端的全量状态。
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub version: String,
    pub server_url: String,
    pub started_at: i64,
    pub rooms: Vec<RoomState>,
    pub login: LoginState,
    /// 已经抹掉密钥的配置（见 AppConfig::to_public_value）：
    /// 这份快照会广播给所有 WebSocket 客户端，不能带 API Key。
    pub config: serde_json::Value,
    pub tts_backend: String,
    pub tts_dropped: u64,
    pub history_dir: String,
}

/// 广播给所有前端的消息。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerEvent {
    // 事件本身较大（带昵称/头像/勋章），装箱避免整个枚举按最大变体分配
    Event(Box<Event>),
    Snapshot(Box<Snapshot>),
    Speak(TtsJob),
    Notice { level: String, message: String },
}

struct SeenIds {
    set: HashSet<String>,
    order: VecDeque<String>,
}

pub struct Engine {
    inner: Arc<Inner>,
}

/// 观众榜缓存。面板每 30 秒轮询一次，多个窗口同时打开时避免重复打 B 站接口。
#[derive(Debug, Clone)]
struct CachedAudience {
    info: AudienceInfo,
    fetched_at: i64,
}

/// ONLINE_RANK_V3 推来的在线榜快照。
#[derive(Debug, Clone)]
struct CachedRoster {
    members: Vec<AudienceMember>,
    updated_at: i64,
}

/// ONLINE_RANK_V3 快照的有效期。B 站会在在线榜变化时推送新快照；
/// 超过这个时间还没更新，就退回 REST 榜，避免把早就离开的人一直挂在面板上。
const ROSTER_TTL_MS: i64 = 10 * 60 * 1000;

/// 不同内容两条弹幕之间的最小间隔。
///
/// 实测 B 站按服务器自然秒限流：同一个秒内最多 1 条，跨秒即可再发。
/// 不卡自然秒边界（服务器时钟与本地有抖动），统一留到 1.1 秒，稳定且不浪费速度。
const SEND_INTERVAL: Duration = Duration::from_millis(1100);

/// 命中 10030（同一秒发送太快）后的重试等待。
const SEND_RATE_RETRY_DELAY: Duration = Duration::from_millis(1200);

/// 相同内容的最短重复间隔。实测同一条弹幕约 5 秒内重复会返回 10031，
/// 本地提前按 5.5 秒卡住，避免先撞一次错误再重试。
const SEND_DUPLICATE_INTERVAL: Duration = Duration::from_millis(5500);

/// 命中 10031（相同内容太频繁）后的重试等待。
const SEND_DUPLICATE_RETRY_DELAY: Duration = Duration::from_millis(5500);

/// 限流错误最多重试几次。
const SEND_MAX_ATTEMPTS: usize = 2;

/// 后台待发送任务队列容量；队列满时在发出第一条前直接拒绝新请求。
const SEND_QUEUE_CAPACITY: usize = 32;

/// 同时等待发送的 HTTP 请求（首条弹幕 / 表情）上限。超过直接提示稍后再试，
/// 避免大量并发请求在 `acquire_send_slot` 里无限堆积任务。
const SEND_MAX_INFLIGHT: usize = 8;

/// 后台队列里「还没发出去的分片」总配额。一个 64 片的长弹幕会占满它，
/// 防止 32 个任务各自塞 63 片拖出几小时的发送队列。
const SEND_QUEUE_CHUNK_CAPACITY: usize = sender::CHAT_MAX_CHUNKS;

/// 发送节奏。所有房间共用（B 站的限制按账号算）。
///
/// `last` 和 `recent` 记录的是「已经预订出去的发送时刻」：在真正发 HTTP 请求前
/// 先占位，这样任务在请求过程中被取消时，下一次也不会因为状态没更新而撞限流。
#[derive(Debug, Default)]
struct SendClock {
    /// 上一次预订的发送时间，用于不同内容的 1.1 秒间隔。
    last: Option<Instant>,
    /// 最近预订发送的内容及时间，用于相同内容的 5.5 秒冷却。
    recent: Vec<(String, Instant)>,
}

impl SendClock {
    fn prune(&mut self, now: Instant) {
        self.recent
            .retain(|(_, at)| now.saturating_duration_since(*at) < SEND_DUPLICATE_INTERVAL);
    }

    /// 按当前节奏，距离下一次允许发送还要等多久。
    fn wait_for(&self, key: &str, now: Instant) -> Duration {
        let mut wait = Duration::ZERO;
        if let Some(last) = self.last {
            wait = wait.max(SEND_INTERVAL.saturating_sub(now.saturating_duration_since(last)));
        }
        if let Some((_, at)) = self.recent.iter().find(|(text, _)| text == key) {
            wait = wait
                .max(SEND_DUPLICATE_INTERVAL.saturating_sub(now.saturating_duration_since(*at)));
        }
        wait
    }

    /// 在拿到锁且确认可以立即发送后，占下这个时间点。
    fn reserve(&mut self, key: &str, now: Instant) {
        self.prune(now);
        self.last = Some(now);
        self.recent.push((key.to_string(), now));
    }

    /// 这一次预订最终没有发出去（限流错误会重试）时释放相同内容冷却。
    /// `last` 仍然保留，所以下一条（包括重试）依然要等满 1.1 秒节奏；
    /// 不释放的话，10030 的 1.2 秒重试会被自己刚占的 5.5 秒冷却挡住。
    fn release(&mut self, key: &str, at: Instant) {
        if let Some(pos) = self
            .recent
            .iter()
            .rposition(|(item, reserved_at)| item == key && *reserved_at == at)
        {
            self.recent.remove(pos);
        }
    }
}

/// 排队等待发送的一批弹幕（长文本已经切好）。
#[derive(Debug)]
struct SendJob {
    room_id: u64,
    chunks: Vec<String>,
    /// 这批分片在整个输入里从第几条开始（第一条同步发，剩下的从 1 开始）
    start: usize,
    /// 整个输入一共拆成几条
    total: usize,
    credentials: Credentials,
    config: crate::config::SendConfig,
    /// 占住这批后续分片在后台队列里的容量配额；处理完自动释放。
    _queue_permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

struct Inner {
    http: HttpClient,
    config: Arc<RwLock<AppConfig>>,
    rooms: RwLock<BTreeMap<u64, RoomState>>,
    cancels: Mutex<HashMap<u64, CancellationToken>>,
    events: broadcast::Sender<ServerEvent>,
    history: Arc<HistoryStore>,
    tts: TtsHandle,
    login: RwLock<LoginState>,
    /// 登录凭据。弹幕客户端也要读它：登录态下 getDanmuInfo 返回的 token 绑定了账号，
    /// WebSocket 握手必须带同一份 Cookie 与 uid，否则服务端会直接断开。
    credentials: Arc<RwLock<Option<Credentials>>>,
    seen: Mutex<HashMap<u64, SeenIds>>,
    audiences: Mutex<HashMap<u64, CachedAudience>>,
    rank_rosters: Mutex<HashMap<u64, CachedRoster>>,
    last_info_refresh: Mutex<HashMap<u64, i64>>,
    /// 刚发出、等待 B 站回推的弹幕文本，用于去掉重复回显
    pending_echoes: std::sync::Mutex<HashMap<u64, VecDeque<(String, i64)>>>,
    /// 本地回显 id 的自增序号
    echo_seq: std::sync::atomic::AtomicU64,
    /// 串行化「改配置 + 落盘」，避免多个入口互相覆盖
    config_io: tokio::sync::Mutex<()>,
    /// 长弹幕发送队列：有界，按 B 站频率限制逐条发出
    send_tx: mpsc::Sender<SendJob>,
    /// 所有发送入口共用的节奏闸门
    send_gate: Arc<tokio::sync::Mutex<SendClock>>,
    /// 同时在途的发送请求上限
    send_limiter: Arc<Semaphore>,
    /// 后台队列里尚未发送的分片总配额
    send_queue_chunks: Arc<Semaphore>,
    started_at: i64,
    server_url: std::sync::Mutex<String>,
}

impl Clone for Engine {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl Engine {
    /// 载入配置、启动 TTS 与自动订阅。
    pub async fn start(config: AppConfig) -> Result<Self> {
        Self::start_with_credentials(config, Credentials::load()).await
    }

    /// 指定登录凭据启动。测试传 None，避免读到开发机上的真实账号而改变断言。
    pub async fn start_with_credentials(
        config: AppConfig,
        credentials: Option<Credentials>,
    ) -> Result<Self> {
        let config = config.sanitized();
        let http = HttpClient::new()?;

        let mut login = LoginState::default();
        if let Some(creds) = &credentials {
            http.set_cookie(creds.cookie());
            login = LoginState {
                logged_in: true,
                uid: creds.dede_user_id.parse().unwrap_or(0),
                uname: creds.uname.clone(),
                face: creds.face.clone(),
            };
        }

        let history = Arc::new(HistoryStore::new(
            config::data_dir().join("history"),
            config.danmaku.history_limit,
        ));
        let config = Arc::new(RwLock::new(config));
        let (events, _) = broadcast::channel(2048);

        let (tts_out_tx, mut tts_out_rx) = mpsc::unbounded_channel::<TtsJob>();
        let (tts_notice_tx, mut tts_notice_rx) = mpsc::unbounded_channel::<String>();
        let tts = tts::spawn(config.clone(), tts_out_tx, tts_notice_tx);
        let tts_events = events.clone();
        tokio::spawn(async move {
            while let Some(job) = tts_out_rx.recv().await {
                let _ = tts_events.send(ServerEvent::Speak(job));
            }
        });
        let notice_events = events.clone();
        tokio::spawn(async move {
            while let Some(message) = tts_notice_rx.recv().await {
                let _ = notice_events.send(ServerEvent::Notice {
                    level: "warn".into(),
                    message,
                });
            }
        });

        let (send_tx, mut send_rx) = mpsc::channel::<SendJob>(SEND_QUEUE_CAPACITY);
        let send_gate = Arc::new(tokio::sync::Mutex::new(SendClock::default()));
        let send_limiter = Arc::new(Semaphore::new(SEND_MAX_INFLIGHT));
        let send_queue_chunks = Arc::new(Semaphore::new(SEND_QUEUE_CHUNK_CAPACITY));

        let engine = Self {
            inner: Arc::new(Inner {
                http,
                config,
                rooms: RwLock::new(BTreeMap::new()),
                cancels: Mutex::new(HashMap::new()),
                events,
                history,
                tts,
                login: RwLock::new(login),
                credentials: Arc::new(RwLock::new(credentials)),
                seen: Mutex::new(HashMap::new()),
                audiences: Mutex::new(HashMap::new()),
                rank_rosters: Mutex::new(HashMap::new()),
                last_info_refresh: Mutex::new(HashMap::new()),
                pending_echoes: std::sync::Mutex::new(HashMap::new()),
                echo_seq: std::sync::atomic::AtomicU64::new(1),
                config_io: tokio::sync::Mutex::new(()),
                send_tx,
                send_gate: send_gate.clone(),
                send_limiter,
                send_queue_chunks,
                started_at: now_millis(),
                server_url: std::sync::Mutex::new(String::new()),
            }),
        };

        let engine_for_send = engine.clone();
        tokio::spawn(async move {
            while let Some(job) = send_rx.recv().await {
                engine_for_send.process_send_job(job).await;
            }
        });

        if let Err(err) = engine.refresh_login().await {
            tracing::warn!(%err, "刷新登录信息失败");
        }

        let auto_rooms = engine.inner.config.read().await.rooms.clone();
        for rid in auto_rooms {
            if let Err(err) = engine.add_room(rid).await {
                tracing::warn!(%err, rid, "自动订阅房间失败");
            }
        }
        Ok(engine)
    }

    pub fn set_server_url(&self, url: impl Into<String>) {
        *self.inner.server_url.lock().unwrap() = url.into();
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ServerEvent> {
        self.inner.events.subscribe()
    }

    pub async fn config(&self) -> AppConfig {
        self.inner.config.read().await.clone()
    }

    pub async fn snapshot(&self) -> Snapshot {
        let config = self.inner.config.read().await.clone();
        let rooms = {
            let rooms = self.inner.rooms.read().await;
            rooms.values().cloned().collect::<Vec<_>>()
        };
        let login = self.inner.login.read().await.clone();
        // 先取出来，别让 std 的 MutexGuard 活到后面的 await 上（否则 future 不是 Send）
        let server_url = {
            let guard = self.inner.server_url.lock().unwrap();
            guard.clone()
        };
        let tts_backend = self.inner.tts.backend().await;
        Snapshot {
            version: crate::VERSION.to_string(),
            server_url,
            started_at: self.inner.started_at,
            rooms,
            login,
            config: config.to_public_value(),
            tts_backend,
            tts_dropped: self.inner.tts.dropped(),
            history_dir: self.inner.history.dir().display().to_string(),
        }
    }

    pub async fn broadcast_snapshot(&self) {
        let snapshot = self.snapshot().await;
        let _ = self
            .inner
            .events
            .send(ServerEvent::Snapshot(Box::new(snapshot)));
    }

    pub fn notice(&self, level: &str, message: impl Into<String>) {
        let _ = self.inner.events.send(ServerEvent::Notice {
            level: level.to_string(),
            message: message.into(),
        });
    }

    // ---------------------------------------------------------------- 房间

    pub async fn add_room(&self, rid: u64) -> Result<RoomState> {
        let info = room::fetch_room_info(&self.inner.http, rid).await?;
        let room_id = info.room_id;

        // 检查与插入必须在同一把写锁里，否则并发调用会各 spawn 一套任务
        let state = {
            let mut rooms = self.inner.rooms.write().await;
            if let Some(existing) = rooms.get(&room_id) {
                return Ok(existing.clone());
            }
            let state = RoomState::new(info);
            rooms.insert(room_id, state.clone());
            state
        };

        self.spawn_room_tasks(room_id).await;
        self.mutate_config(|cfg| {
            if !cfg.rooms.contains(&room_id) {
                cfg.rooms.push(room_id);
            }
        })
        .await;
        self.broadcast_snapshot().await;
        // 立刻拉一次在线人数，别等 30s
        self.refresh_stats(room_id).await;
        Ok(state)
    }

    pub async fn remove_room(&self, room_id: u64) -> bool {
        let existed = self.inner.rooms.write().await.remove(&room_id).is_some();
        if let Some(cancel) = self.inner.cancels.lock().await.remove(&room_id) {
            cancel.cancel();
        }
        // 退订后把房间相关的内存状态一并清掉，避免反复加退房间时线性增长
        self.inner.seen.lock().await.remove(&room_id);
        self.inner.audiences.lock().await.remove(&room_id);
        self.inner.rank_rosters.lock().await.remove(&room_id);
        self.inner.last_info_refresh.lock().await.remove(&room_id);
        self.inner.pending_echoes.lock().unwrap().remove(&room_id);
        self.inner.history.forget_room(room_id);

        if existed {
            self.mutate_config(|cfg| cfg.rooms.retain(|id| *id != room_id))
                .await;
            self.broadcast_snapshot().await;
        }
        existed
    }

    /// 主动刷新房间信息（标题 / 分区 / 开播状态 / 粉丝数）。
    pub async fn refresh_room(&self, room_id: u64) -> Result<RoomState> {
        let info = room::fetch_room_info(&self.inner.http, room_id).await?;
        {
            let mut rooms = self.inner.rooms.write().await;
            let Some(state) = rooms.get_mut(&room_id) else {
                return Err(Error::NotFound("该房间未被订阅".into()));
            };
            state.info = info;
            state.status = state.info.status_text().to_string();
        }
        self.inner
            .last_info_refresh
            .lock()
            .await
            .insert(room_id, now_millis());
        self.refresh_stats(room_id).await;
        self.broadcast_snapshot().await;
        // 期间可能被 remove_room 删掉，这里不再 expect
        self.room_state(room_id)
            .await
            .ok_or_else(|| Error::NotFound("该房间已被取消订阅".into()))
    }

    pub async fn room_state(&self, room_id: u64) -> Option<RoomState> {
        self.inner.rooms.read().await.get(&room_id).cloned()
    }

    async fn spawn_room_tasks(&self, room_id: u64) {
        let cancel = CancellationToken::new();
        {
            let mut cancels = self.inner.cancels.lock().await;
            // 若已有旧任务（重复订阅/竞态），先取消，避免同一房间跑两套连接
            if let Some(previous) = cancels.insert(room_id, cancel.clone()) {
                previous.cancel();
            }
        }

        let danmaku_config = self.inner.config.read().await.danmaku.clone();
        let client = DanmakuClient::new(
            room_id,
            self.inner.http.clone(),
            &danmaku_config,
            self.inner.credentials.clone(),
        );
        // 有界通道：消费端慢时反压到 WebSocket 读取侧，避免内存无界增长
        let (tx, mut rx) = mpsc::channel::<ClientEvent>(512);

        let client_cancel = cancel.clone();
        tokio::spawn(async move {
            client.run(tx, client_cancel).await;
        });

        let engine = self.clone();
        tokio::spawn(async move {
            while let Some(event) = rx.recv().await {
                engine.handle_client_event(room_id, event).await;
            }
        });

        let stats_engine = self.clone();
        let stats_cancel = cancel.clone();
        tokio::spawn(async move {
            stats_engine.stats_loop(room_id, stats_cancel).await;
        });
    }

    async fn handle_client_event(&self, room_id: u64, event: ClientEvent) {
        match event {
            ClientEvent::Connected { host } => {
                tracing::info!(room_id, host, "弹幕已连接");
                self.update_room(room_id, |state| {
                    state.connected = true;
                    state.error = None;
                    state.status = if state.info.is_live() {
                        "直播中".into()
                    } else {
                        "已连接（直播间未开播）".into()
                    };
                })
                .await;
                self.broadcast_snapshot().await;
            }
            ClientEvent::Disconnected { reason } => {
                self.update_room(room_id, |state| {
                    state.connected = false;
                    state.error = Some(reason.clone());
                    state.status = "连接中断，重连中".into();
                })
                .await;
                self.broadcast_snapshot().await;
            }
            ClientEvent::AuthRejected { code } => {
                tracing::warn!(room_id, code, "弹幕认证被拒绝");
                self.notice(
                    "warn",
                    format!("房间 {room_id} 认证失败（code={code}），将自动重试"),
                );
            }
            ClientEvent::Popularity(value) => {
                self.update_room(room_id, |state| {
                    state.info.popularity = value;
                })
                .await;
            }
            ClientEvent::Warning(message) => {
                tracing::warn!(room_id, message, "弹幕客户端告警");
            }
            ClientEvent::Message(event) => {
                self.handle_event(*event).await;
            }
            ClientEvent::Audience(members) => {
                self.store_rank_roster(room_id, members).await;
            }
        }
    }

    async fn update_room(&self, room_id: u64, f: impl FnOnce(&mut RoomState)) {
        let mut rooms = self.inner.rooms.write().await;
        if let Some(state) = rooms.get_mut(&room_id) {
            f(state);
        }
    }

    /// 收到一条外部事件：先做「自己发的弹幕回推」去重，再走正常发布流程。
    async fn handle_event(&self, event: Event) {
        if self.is_echo_of_own_message(&event).await {
            return;
        }
        self.publish_event(event).await;
    }

    /// B 站会把我们刚发的弹幕再推回来一条；本地已经回显过，这条要丢掉，
    /// 否则墙上会出现两条一模一样的。
    async fn is_echo_of_own_message(&self, event: &Event) -> bool {
        let LiveEvent::Chat { user, text, .. } = &event.body else {
            return false;
        };
        let our_uid = self.inner.login.read().await.uid;
        if our_uid == 0 || user.uid != our_uid {
            return false;
        }
        let mut pending = self.inner.pending_echoes.lock().unwrap();
        let Some(queue) = pending.get_mut(&event.room_id) else {
            return false;
        };
        take_pending_echo(queue, text, now_millis())
    }

    async fn publish_event(&self, event: Event) {
        let room_id = event.room_id;
        if !self.mark_seen(room_id, &event.id).await {
            return;
        }

        let live_status_change = match &event.body {
            LiveEvent::LiveStatus { live_status } => Some(*live_status),
            _ => None,
        };

        if live_status_change.is_some() {
            // 开播/下播时丢掉上一场的在线榜，别让旧观众挂在新一场直播里。
            self.clear_audience_state(room_id).await;
        }

        self.update_room(room_id, |state| {
            state.message_count += 1;
            state.last_event_at = Some(event.ts);
            match &event.body {
                LiveEvent::Popularity { value } => state.info.popularity = *value,
                LiveEvent::OnlineRank { count, text } => {
                    state.online = Some(*count);
                    state.online_text = text.clone();
                }
                LiveEvent::LiveStatus { live_status } => {
                    state.info.live_status = *live_status;
                    state.status = state.info.status_text().to_string();
                }
                LiveEvent::RoomUpdate {
                    fans: Some(fans), ..
                } => state.info.attention = *fans,
                _ => {}
            }
        })
        .await;

        if self.inner.config.read().await.danmaku.keep_history {
            self.inner.history.append(&event);
        }
        self.maybe_speak(&event).await;
        let _ = self.inner.events.send(ServerEvent::Event(Box::new(event)));

        if live_status_change.is_some() {
            self.refresh_stats(room_id).await;
            self.broadcast_snapshot().await;
        }
    }

    async fn mark_seen(&self, room_id: u64, id: &str) -> bool {
        let mut seen = self.inner.seen.lock().await;
        let entry = seen.entry(room_id).or_insert_with(|| SeenIds {
            set: HashSet::new(),
            order: VecDeque::new(),
        });
        if !entry.set.insert(id.to_string()) {
            return false;
        }
        entry.order.push_back(id.to_string());
        while entry.order.len() > 4000 {
            if let Some(old) = entry.order.pop_front() {
                entry.set.remove(&old);
            }
        }
        true
    }

    async fn maybe_speak(&self, event: &Event) {
        let tts_config = self.inner.config.read().await.tts.clone();
        if !tts_config.enabled {
            return;
        }
        if !tts::should_read(&event.body, &tts_config) {
            return;
        }
        let Some(text) = event.body.tts_text() else {
            return;
        };
        let text = tts::truncate(&tts::sanitize(&text), tts_config.max_chars);
        if !text.trim().is_empty() {
            self.inner.tts.speak(event.kind(), text);
        }
    }

    async fn stats_loop(&self, room_id: u64, cancel: CancellationToken) {
        let interval = self
            .inner
            .config
            .read()
            .await
            .danmaku
            .stats_interval_seconds
            .max(10);
        let mut ticker = tokio::time::interval(Duration::from_secs(interval));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = ticker.tick() => {}
            }
            if self.refresh_stats(room_id).await {
                self.broadcast_snapshot().await;
            }
        }
    }

    async fn refresh_stats(&self, room_id: u64) -> bool {
        let Some(uid) = self.room_state(room_id).await.map(|state| state.info.uid) else {
            return false;
        };
        let mut changed = false;

        if let Ok(info) = room::fetch_audience(&self.inner.http, room_id, uid, 50).await {
            let info = self.compose_audience(room_id, info).await;
            self.store_audience(room_id, &info).await;
            let mut rooms = self.inner.rooms.write().await;
            if let Some(state) = rooms.get_mut(&room_id) {
                if state.online != info.online || state.online_text != info.online_text {
                    changed = true;
                }
                state.online = info.online;
                state.online_text = info.online_text.clone();
            }
        }

        let need_info = {
            let map = self.inner.last_info_refresh.lock().await;
            map.get(&room_id)
                .map(|ts| now_millis() - ts > 300_000)
                .unwrap_or(true)
        };
        if need_info && let Ok(info) = room::fetch_room_info(&self.inner.http, room_id).await {
            let mut rooms = self.inner.rooms.write().await;
            if let Some(state) = rooms.get_mut(&room_id) {
                if state.info != info {
                    changed = true;
                }
                state.info = info;
                state.status = state.info.status_text().to_string();
            }
            drop(rooms);
            self.inner
                .last_info_refresh
                .lock()
                .await
                .insert(room_id, now_millis());
        }
        changed
    }

    /// 官方在线榜观众列表。10 秒内复用缓存，避免面板轮询打爆 B 站接口。
    pub async fn audience(&self, room_id: u64) -> Result<AudienceInfo> {
        let uid = self
            .room_state(room_id)
            .await
            .map(|state| state.info.uid)
            .ok_or_else(|| Error::NotFound("该房间未被订阅".into()))?;
        {
            let cache = self.inner.audiences.lock().await;
            if let Some(cached) = cache.get(&room_id)
                && now_millis() - cached.fetched_at < 10_000
            {
                return Ok(cached.info.clone());
            }
        }
        let info = room::fetch_audience(&self.inner.http, room_id, uid, 50).await?;
        let info = self.compose_audience(room_id, info).await;
        self.store_audience(room_id, &info).await;
        Ok(info)
    }

    /// ONLINE_RANK_V3 是官方在线榜的实时快照；存下来作为「谁在线」的权威来源。
    async fn store_rank_roster(&self, room_id: u64, mut members: Vec<AudienceMember>) {
        // 空列表也是有效快照：官方明确说「现在没有在线观众」。
        // 不能删掉缓存，否则会退回 REST 榜，把刚离开的人又显示出来。
        let mut seen = HashSet::new();
        members.retain(|member| member.uid != 0 && seen.insert(member.uid));
        members.sort_by(|left, right| {
            left.rank
                .cmp(&right.rank)
                .then(right.score.cmp(&left.score))
        });
        self.inner.rank_rosters.lock().await.insert(
            room_id,
            CachedRoster {
                members,
                updated_at: now_millis(),
            },
        );
        self.inner.audiences.lock().await.remove(&room_id);
    }

    async fn clear_audience_state(&self, room_id: u64) {
        self.inner.rank_rosters.lock().await.remove(&room_id);
        self.inner.audiences.lock().await.remove(&room_id);
    }

    /// 把 REST 榜与 ONLINE_RANK_V3 快照合并成展示列表。
    ///
    /// 关键点：**快照新鲜时它决定「谁在线」**，REST 榜只补贡献值 / 勋章；
    /// 本地事件里见过的人不算在线（他们可能早就退出了）。
    async fn compose_audience(&self, room_id: u64, mut info: AudienceInfo) -> AudienceInfo {
        let now = now_millis();
        let anchor_uid = self
            .room_state(room_id)
            .await
            .map(|state| state.info.uid)
            .unwrap_or(0);
        let roster = self.inner.rank_rosters.lock().await.get(&room_id).cloned();
        info.members = compose_members(info.members, roster.as_ref(), now);
        remove_anchor(&mut info.members, anchor_uid);
        cap_to_online(&mut info.members, info.online);
        if info.online.is_none() && !info.members.is_empty() {
            info.online = Some(info.members.len() as u64);
            if info.online_text.trim().is_empty() {
                info.online_text = crate::model::format_count(info.members.len() as u64);
            }
        }
        info
    }

    async fn store_audience(&self, room_id: u64, info: &AudienceInfo) {
        self.inner.audiences.lock().await.insert(
            room_id,
            CachedAudience {
                info: info.clone(),
                fetched_at: now_millis(),
            },
        );
    }

    // ---------------------------------------------------------------- 发送

    pub async fn send_danmaku(&self, room_id: u64, text: &str) -> Result<usize> {
        let credentials = self
            .inner
            .credentials
            .read()
            .await
            .clone()
            .filter(Credentials::is_valid)
            .ok_or(Error::NotLoggedIn)?;
        sender::validate_total(text)?;
        let send_config = self.inner.config.read().await.send.clone();
        // B 站单条上限是 80 字宽；配置里改大也不越过它，否则会被 1003212 拒掉。
        let max_units = send_config.max_length.clamp(1, SEND_MAX_LENGTH);
        let chunks = sender::split_batches(text, max_units);
        if chunks.is_empty() {
            return Err(Error::Send {
                code: -1,
                message: "弹幕内容不能为空".into(),
            });
        }
        sender::validate_batches(&chunks, &send_config)?;
        let total = chunks.len();
        let mut job = SendJob {
            room_id,
            chunks,
            start: 0,
            total,
            credentials,
            config: send_config,
            _queue_permit: None,
        };
        // 同一时刻只允许少量请求在闸门前等待 / 发送；超出的直接拒绝，
        // 防止无限并发任务堆积在 acquire_send_slot 里。
        let _inflight = self
            .inner
            .send_limiter
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Send {
                code: -1,
                message: "当前发送请求过多，请稍后再试".into(),
            })?;
        // 第一条同步发：登录过期 / 被禁言 / 风控这类错误要立刻回到输入条，
        // 不能等后台队列再通过 WebSocket 提示。先把后续分片的队列槽位和
        // 分片总配额预订好，队列满时在发出第一条之前就拒绝。
        let remaining = job.chunks.len().saturating_sub(1);
        let queue_permit = if remaining > 0 {
            Some(
                self.inner
                    .send_queue_chunks
                    .clone()
                    .try_acquire_many_owned(remaining as u32)
                    .map_err(|_| Error::Send {
                        code: -1,
                        message: "发送队列已满，请稍后再试".into(),
                    })?,
            )
        } else {
            None
        };
        let permit = if job.chunks.len() > 1 {
            Some(self.inner.send_tx.try_reserve().map_err(|err| match err {
                mpsc::error::TrySendError::Full(_) => Error::Send {
                    code: -1,
                    message: "发送队列已满，请稍后再试".into(),
                },
                mpsc::error::TrySendError::Closed(_) => Error::other("发送队列已关闭"),
            })?)
        } else {
            None
        };
        let first = job.chunks.remove(0);
        self.send_one_chunk(&job, &first).await?;
        self.publish_local_chat(job.room_id, &job.credentials, &first)
            .await;
        if let Some(permit) = permit {
            job.start = 1;
            job._queue_permit = queue_permit;
            permit.send(job);
        }
        Ok(total)
    }

    /// 后台发送一批已经切好的弹幕：逐条限速、失败时把原因转成界面提示。
    async fn process_send_job(&self, job: SendJob) {
        for (index, chunk) in job.chunks.iter().enumerate() {
            match self.send_one_chunk(&job, chunk).await {
                Ok(()) => {
                    self.publish_local_chat(job.room_id, &job.credentials, chunk)
                        .await;
                }
                Err(err) => {
                    let prefix = if job.total > 1 {
                        format!("第 {}/{} 条发送失败", job.start + index + 1, job.total)
                    } else {
                        "发送失败".to_string()
                    };
                    let remaining = job.chunks.len().saturating_sub(index + 1);
                    let suffix = if remaining > 0 {
                        format!("，剩余 {remaining} 条未发送")
                    } else {
                        String::new()
                    };
                    tracing::warn!(room_id = job.room_id, %err, "弹幕发送失败");
                    self.notice("error", format!("{prefix}：{err}{suffix}"));
                    return;
                }
            }
        }
    }

    /// 发一条，命中限流时按错误码分类等待后重试。
    async fn send_one_chunk(&self, job: &SendJob, chunk: &str) -> Result<()> {
        sender::validate(chunk, &job.config)?;
        let key = send_key(chunk, "");
        let mut attempts = 0;
        loop {
            let reserved_at = self.acquire_send_slot(&key).await;
            let result = sender::send_danmaku(
                &self.inner.http,
                &job.credentials,
                job.room_id,
                chunk,
                &job.config,
            )
            .await;
            match result {
                Ok(()) => return Ok(()),
                Err(err) => {
                    let Some(delay) = retry_delay(&err) else {
                        self.release_send_slot(&key, reserved_at).await;
                        return Err(err);
                    };
                    // 这次尝试没有发出去，释放占位；否则 10030 的 1.2 秒重试
                    // 会被同内容 5.5 秒冷却挡住。
                    self.release_send_slot(&key, reserved_at).await;
                    if attempts >= SEND_MAX_ATTEMPTS {
                        return Err(err);
                    }
                    attempts += 1;
                    tracing::warn!(attempts, ?delay, "发送受限，等待后重试");
                    tokio::time::sleep(delay).await;
                }
            }
        }
    }

    /// 等到同时满足「距上一条满 [SEND_INTERVAL]」和「相同内容满
    /// [SEND_DUPLICATE_INTERVAL]」，并预订这个发送时间点。
    ///
    /// 锁只在计算 wait 和占位时持有；等待期间释放锁，所以相同内容的 5.5 秒冷却
    /// 不会把其他内容 / 其他房间一起卡住。多个等待者会循环重试，先醒来的先占位。
    async fn acquire_send_slot(&self, key: &str) -> Instant {
        loop {
            let wait = {
                let mut gate = self.inner.send_gate.lock().await;
                let now = Instant::now();
                gate.prune(now);
                let wait = gate.wait_for(key, now);
                if wait.is_zero() {
                    gate.reserve(key, now);
                    return now;
                }
                wait
            };
            tokio::time::sleep(wait).await;
        }
    }

    async fn release_send_slot(&self, key: &str, reserved_at: Instant) {
        let mut gate = self.inner.send_gate.lock().await;
        gate.release(key, reserved_at);
    }

    /// 把刚发出去的一条弹幕在本地弹幕墙里回显。
    async fn publish_local_chat(&self, room_id: u64, credentials: &Credentials, text: &str) {
        // B 站随后推回的同一条由 is_echo_of_own_message 丢弃。
        // id 用自增序号，避免同一毫秒连发两条时撞 id 被 mark_seen 吞掉。
        let seq = self
            .inner
            .echo_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.remember_echo(room_id, text.trim());
        let event = Event {
            id: format!("local-{}-{}", now_millis(), seq),
            ts: now_millis(),
            room_id,
            body: LiveEvent::Chat {
                user: User {
                    uid: credentials.dede_user_id.parse().unwrap_or(0),
                    name: credentials.uname.clone(),
                    face: credentials.face.clone(),
                    ..Default::default()
                },
                text: text.trim().to_string(),
                emoticon: None,
                emots: Vec::new(),
            },
        };
        self.publish_event(event).await;
    }

    /// 记下「刚发出去、等待确认」的弹幕，供回推去重用。
    fn remember_echo(&self, room_id: u64, text: &str) {
        let mut pending = self.inner.pending_echoes.lock().unwrap();
        let queue = pending.entry(room_id).or_default();
        let now = now_millis();
        queue.retain(|(_, ts)| now - ts < ECHO_TTL_MS);
        queue.push_back((text.to_string(), now));
        if queue.len() > 16 {
            queue.pop_front();
        }
    }

    // ---------------------------------------------------------------- 开播 / 停播

    /// 用当前登录账号开播：要么拿到推流地址与密钥，要么被要求先完成身份验证。
    pub async fn start_live(&self, room_id: u64) -> Result<live::StartOutcome> {
        let credentials = self
            .inner
            .credentials
            .read()
            .await
            .clone()
            .filter(Credentials::is_valid)
            .ok_or(Error::NotLoggedIn)?;
        let state = self
            .room_state(room_id)
            .await
            .ok_or_else(|| Error::NotFound("该房间未被订阅".into()))?;
        let outcome =
            live::start(&self.inner.http, &credentials, room_id, state.info.area_id).await?;
        if matches!(outcome, live::StartOutcome::Stream { .. }) {
            self.notice("success", "开播成功：把推流地址和密钥填入 OBS 后开始推流");
            // B 站的开播状态要推流后才会变；刷新一次拿最新标题/状态即可
            if let Err(err) = self.refresh_room(room_id).await {
                tracing::warn!(%err, room_id, "开播后刷新房间信息失败");
            }
        }
        Ok(outcome)
    }

    /// 停播（不影响已经连上的弹幕连接）。
    pub async fn stop_live(&self, room_id: u64) -> Result<()> {
        let credentials = self
            .inner
            .credentials
            .read()
            .await
            .clone()
            .filter(Credentials::is_valid)
            .ok_or(Error::NotLoggedIn)?;
        live::stop(&self.inner.http, &credentials, room_id).await?;
        self.notice("success", "已停播");
        if let Err(err) = self.refresh_room(room_id).await {
            tracing::warn!(%err, room_id, "停播后刷新房间信息失败");
        }
        Ok(())
    }

    // ---------------------------------------------------------------- 直播间设置

    /// 取登录凭据；没登录直接报错，避免各个设置接口重复判断。
    async fn creds(&self) -> Result<Credentials> {
        self.inner
            .credentials
            .read()
            .await
            .clone()
            .filter(Credentials::is_valid)
            .ok_or(Error::NotLoggedIn)
    }

    /// 读直播间当前设置（标题 / 分区 / 封面 / 公告）。
    pub async fn room_settings(&self, room_id: u64) -> Result<manage::RoomSettings> {
        let credentials = self.creds().await?;
        manage::fetch(&self.inner.http, &credentials, room_id).await
    }

    /// 分区目录 + 最近用过的分区。
    pub async fn room_areas(&self, room_id: u64) -> Result<manage::AreaOptions> {
        let credentials = self.creds().await?;
        let areas = manage::areas(&self.inner.http, &credentials).await?;
        let recent = manage::recent_areas(&self.inner.http, &credentials, room_id, &areas)
            .await
            .unwrap_or_default();
        Ok(manage::AreaOptions { areas, recent })
    }

    /// 保存直播间设置：只提交真正变了的字段。
    pub async fn update_room_settings(
        &self,
        room_id: u64,
        title: Option<String>,
        area_id: Option<u64>,
        announcement: Option<String>,
    ) -> Result<manage::RoomSettings> {
        let credentials = self.creds().await?;
        if let Some(title) = title.as_deref() {
            manage::set_title(&self.inner.http, &credentials, room_id, title).await?;
        }
        if let Some(area_id) = area_id {
            manage::set_area(&self.inner.http, &credentials, room_id, area_id).await?;
        }
        if let Some(announcement) = announcement.as_deref() {
            manage::set_announcement(&self.inner.http, &credentials, announcement).await?;
        }
        // 标题/分区都会出现在头部与弹幕面板里，刷新一次让大家看到
        if let Err(err) = self.refresh_room(room_id).await {
            tracing::warn!(%err, room_id, "保存直播间设置后刷新房间信息失败");
        }
        manage::fetch(&self.inner.http, &credentials, room_id).await
    }

    /// 上传直播间封面（前端给的是 base64 或 data URL）。
    pub async fn upload_room_cover_data(&self, data: &str) -> Result<manage::CoverOutcome> {
        let raw = manage::decode_cover_data(data)?;
        let credentials = self.creds().await?;
        manage::upload_cover(&self.inner.http, &credentials, &raw).await
    }

    /// 上传直播间封面（前端给的是图片链接，由后端下载后再传）。
    pub async fn upload_room_cover_url(&self, url: &str) -> Result<manage::CoverOutcome> {
        let raw = manage::download_cover(&self.inner.http, url).await?;
        let credentials = self.creds().await?;
        manage::upload_cover(&self.inner.http, &credentials, &raw).await
    }

    // ---------------------------------------------------------------- 表情

    /// 拉取表情面板（官方 / 第三方 IP / 粉丝牌自定义都在里面）。
    pub async fn emoticons(&self, room_id: u64) -> Result<Vec<emoticon::EmoticonPackage>> {
        let credentials = self.creds().await?;
        emoticon::fetch(&self.inner.http, &credentials, room_id).await
    }

    /// 发一条表情弹幕：成功后本地立刻回显，图上得去也看得见。
    ///
    /// 回显形状跟着 B 站回推走：只有无文本的 `dm_type=1` 兜底表情回显成大图；
    /// 有文本的一律按正文行内表情回显。因为带文本时 B 站走的是文本展开路径，
    /// 不认 `unique` 的大表情标识，回显不能比真实直播间多一张图。
    #[allow(clippy::too_many_arguments)]
    pub async fn send_emoticon(
        &self,
        room_id: u64,
        unique: &str,
        text: &str,
        id: u64,
        url: &str,
        width: u32,
        height: u32,
    ) -> Result<()> {
        let credentials = self.creds().await?;
        let send_config = self.inner.config.read().await.send.clone();
        let url = url.trim();
        if url.chars().count() > sender::EMOTICON_URL_MAX_CHARS {
            return Err(Error::Send {
                code: -2,
                message: format!(
                    "表情图片地址过长（最多 {} 个字符）",
                    sender::EMOTICON_URL_MAX_CHARS
                ),
            });
        }
        let max_length = send_config.max_length.clamp(1, SEND_MAX_LENGTH);
        sender::validate_emoticon(unique, text, max_length)?;
        let key = send_key(text, unique);
        let _inflight = self
            .inner
            .send_limiter
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Send {
                code: -1,
                message: "当前发送请求过多，请稍后再试".into(),
            })?;
        let mut attempts = 0;
        loop {
            // 和普通弹幕共用节奏闸门：表情也是弹幕，同样受 10030 / 10031 约束
            let reserved_at = self.acquire_send_slot(&key).await;
            let result = sender::send_emoticon(
                &self.inner.http,
                &credentials,
                room_id,
                unique,
                text,
                id,
                &send_config,
            )
            .await;
            match result {
                Ok(()) => break,
                Err(err) => {
                    let Some(delay) = retry_delay(&err) else {
                        self.release_send_slot(&key, reserved_at).await;
                        return Err(err);
                    };
                    self.release_send_slot(&key, reserved_at).await;
                    if attempts >= SEND_MAX_ATTEMPTS {
                        return Err(err);
                    }
                    attempts += 1;
                    tracing::warn!(attempts, ?delay, "表情发送受限，等待后重试");
                    tokio::time::sleep(delay).await;
                }
            }
        }

        let seq = self
            .inner
            .echo_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.remember_echo(room_id, text.trim());
        let text = text.trim();
        let url = url.trim();
        let sticker = text.is_empty() && !unique.trim().is_empty();
        let event = Event {
            id: format!("local-{}-{}", now_millis(), seq),
            ts: now_millis(),
            room_id,
            body: LiveEvent::Chat {
                user: User {
                    uid: credentials.dede_user_id.parse().unwrap_or(0),
                    name: credentials.uname.clone(),
                    face: credentials.face.clone(),
                    ..Default::default()
                },
                text: text.to_string(),
                emoticon: if sticker {
                    Some(url.to_string()).filter(|url| !url.is_empty())
                } else {
                    None
                },
                emots: if !sticker && !text.is_empty() && !url.is_empty() {
                    vec![ChatEmoticon {
                        text: text.to_string(),
                        url: url.to_string(),
                        width,
                        height,
                    }]
                } else {
                    Vec::new()
                },
            },
        };
        self.publish_event(event).await;
        Ok(())
    }

    // ---------------------------------------------------------------- 登录

    pub async fn login_state(&self) -> LoginState {
        self.inner.login.read().await.clone()
    }

    pub async fn start_qr_login(&self) -> Result<QrSession> {
        login::qr_generate(&self.inner.http).await
    }

    pub async fn poll_qr_login(&self, key: &str) -> Result<QrPoll> {
        let poll = login::qr_poll(&self.inner.http, key).await?;
        if poll.status == "success" {
            if let Err(err) = self.refresh_login().await {
                tracing::warn!(%err, "刷新登录信息失败");
            }
            self.broadcast_snapshot().await;
        }
        Ok(poll)
    }

    pub async fn refresh_login(&self) -> Result<()> {
        let credentials = self.inner.credentials.read().await.clone();
        let Some(mut credentials) = credentials else {
            return Ok(());
        };
        if !credentials.is_valid() {
            return Ok(());
        }
        self.inner.http.set_cookie(credentials.cookie());
        let profile: Profile = login::fetch_profile(&self.inner.http)
            .await
            .unwrap_or_default();
        if profile.uid > 0 {
            credentials.uname = profile.uname.clone();
            credentials.face = profile.face.clone();
            credentials.dede_user_id = profile.uid.to_string();
            *self.inner.login.write().await = LoginState {
                logged_in: true,
                uid: profile.uid,
                uname: profile.uname,
                face: profile.face,
            };
            *self.inner.credentials.write().await = Some(credentials);
        }
        Ok(())
    }

    pub async fn logout(&self) -> Result<()> {
        Credentials::clear()?;
        // 别让 HTTP 客户端继续带着旧 SESSDATA 去请求 B 站
        self.inner.http.set_cookie("");
        *self.inner.credentials.write().await = None;
        *self.inner.login.write().await = LoginState::default();
        self.broadcast_snapshot().await;
        Ok(())
    }

    // ---------------------------------------------------------------- 配置

    pub async fn update_config(&self, config: AppConfig) -> Result<AppConfig> {
        let config = config.sanitized();
        // 前端拿不到明文 API Key（出站时已经被抹掉），所以空值表示「不修改」。
        let keep_api_key = config.tts.mimo.api_key.is_empty();
        let saved = self
            .mutate_config(|current| {
                let previous_key = std::mem::take(&mut current.tts.mimo.api_key);
                *current = config;
                if keep_api_key {
                    current.tts.mimo.api_key = previous_key;
                }
            })
            .await;
        // 设置页改后端 / API Key 后立刻反映到 snapshot.tts_backend，不必等下一次播报
        let backend = tts::resolve_backend(&saved.tts).await;
        self.inner.tts.set_backend(backend).await;
        self.broadcast_snapshot().await;
        Ok(saved)
    }

    /// 串行化「修改配置 + 落盘」。所有改配置的入口都走这里，
    /// 否则 add_room / remove_room / update_config 并发时会互相覆盖。
    async fn mutate_config(&self, mutate: impl FnOnce(&mut AppConfig)) -> AppConfig {
        let _io = self.inner.config_io.lock().await;
        let snapshot = {
            let mut config = self.inner.config.write().await;
            mutate(&mut config);
            config.clone()
        };
        if let Err(err) = snapshot.save() {
            tracing::warn!(%err, "保存配置失败");
        }
        snapshot
    }

    // ---------------------------------------------------------------- 历史

    pub async fn history(
        &self,
        room_id: u64,
        kinds: &[String],
        keyword: Option<&str>,
        limit: usize,
    ) -> Vec<Event> {
        self.inner.history.query(room_id, kinds, keyword, limit)
    }

    pub fn export_history(&self, room_id: u64, format: ExportFormat) -> Result<String> {
        self.inner.history.export(room_id, format)
    }

    pub fn export_file_name(&self, room_id: u64, format: ExportFormat) -> String {
        self.inner.history.export_file_name(room_id, format)
    }

    pub fn clear_history(&self, room_id: u64) -> Result<()> {
        self.inner.history.clear(room_id)
    }

    pub fn history_size(&self, room_id: u64) -> u64 {
        self.inner.history.file_size(room_id)
    }

    // ---------------------------------------------------------------- TTS

    /// 试听。MiMo 走同步路径，配置错误（没填 Key、网络失败）会直接返回给接口；
    /// 其它后端仍交给队列，由浏览器 / 命令行异步播放。
    pub async fn speak_test(&self, text: &str) -> std::result::Result<String, String> {
        let text = tts::truncate(&tts::sanitize(text), 100);
        let cfg = self.inner.config.read().await.tts.clone();
        if cfg.provider == TtsProvider::Mimo {
            let label = tts::speak_mimo_now(&cfg, &text).await?;
            self.inner.tts.set_backend(label.clone()).await;
            return Ok(label);
        }
        self.inner.tts.speak("test", text);
        Ok(self.inner.tts.backend().await)
    }

    pub fn tts_dropped(&self) -> u64 {
        self.inner.tts.dropped()
    }

    pub async fn shutdown(&self) {
        let cancels = self.inner.cancels.lock().await;
        for cancel in cancels.values() {
            cancel.cancel();
        }
    }
}

/// 本地回显与 B 站回推之间的匹配窗口
const ECHO_TTL_MS: i64 = 20_000;

/// 官方实时在线榜（ONLINE_RANK_V3）是「谁现在真的在房间里」的唯一权威来源。
/// 快照新鲜时只用它的人，REST 榜只用来给同一个人补贡献值 / 勋章；
/// 快照过期或还没收到时才退回 REST 榜。本地历史观众不算在线。
fn compose_members(
    rest: Vec<AudienceMember>,
    roster: Option<&CachedRoster>,
    now: i64,
) -> Vec<AudienceMember> {
    let fresh = roster.filter(|roster| now.saturating_sub(roster.updated_at) <= ROSTER_TTL_MS);
    let mut merged: BTreeMap<u64, AudienceMember> = BTreeMap::new();
    match fresh {
        Some(roster) => {
            // 先放官方实时榜的人（决定「谁在线」），再拿 REST 榜补细节
            for member in &roster.members {
                merge_member(&mut merged, member.clone());
            }
            for member in rest {
                if let Some(existing) = merged.get_mut(&member.uid) {
                    enrich_member(existing, member);
                }
            }
        }
        None => {
            for member in rest {
                merge_member(&mut merged, member);
            }
        }
    }
    let mut members: Vec<_> = merged.into_values().collect();
    let rank_key = |member: &AudienceMember| {
        if member.rank == 0 {
            u32::MAX
        } else {
            member.rank
        }
    };
    members.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then(rank_key(left).cmp(&rank_key(right)))
            .then(left.name.cmp(&right.name))
    });
    for (index, member) in members.iter_mut().enumerate() {
        member.rank = index as u32 + 1;
    }
    members
}

/// 用 REST 榜给实时榜里的同一个人补分数 / 勋章，但保留实时榜的名次。
fn enrich_member(existing: &mut AudienceMember, extra: AudienceMember) {
    if existing.name.trim().is_empty() {
        existing.name = extra.name;
    }
    if existing.face.trim().is_empty() {
        existing.face = extra.face;
    }
    existing.score = existing.score.max(extra.score);
    existing.guard_level = existing.guard_level.max(extra.guard_level);
    existing.wealth_level = existing.wealth_level.max(extra.wealth_level);
    if existing.medal.is_none() {
        existing.medal = extra.medal;
    }
}

/// 在线榜接口有时把主播自己也列进去；「房间观众」列表里不应该出现主播。
fn remove_anchor(members: &mut Vec<AudienceMember>, anchor_uid: u64) {
    if anchor_uid == 0 {
        return;
    }
    let before = members.len();
    members.retain(|member| member.uid != anchor_uid);
    if members.len() != before {
        for (index, member) in members.iter_mut().enumerate() {
            member.rank = index as u32 + 1;
        }
    }
}

/// 面板上的名字不能比官方在线人数还多：接口偶尔会给出一份比 count 更长的
/// 榜单（比如进房时间榜里还留着刚离开的人），这里按 count 截断兜底。
fn cap_to_online(members: &mut Vec<AudienceMember>, online: Option<u64>) {
    if let Some(online) = online {
        let limit = online as usize;
        if members.len() > limit {
            members.truncate(limit);
        }
    }
}

fn merge_member(merged: &mut BTreeMap<u64, AudienceMember>, incoming: AudienceMember) {
    if incoming.uid == 0 {
        return;
    }
    if let Some(existing) = merged.get_mut(&incoming.uid) {
        if existing.name.trim().is_empty() {
            existing.name = incoming.name;
        }
        if existing.face.trim().is_empty() {
            existing.face = incoming.face;
        }
        existing.score = existing.score.max(incoming.score);
        existing.guard_level = existing.guard_level.max(incoming.guard_level);
        existing.wealth_level = existing.wealth_level.max(incoming.wealth_level);
        if existing.medal.is_none() {
            existing.medal = incoming.medal;
        }
        if existing.rank == 0 || (incoming.rank > 0 && incoming.rank < existing.rank) {
            existing.rank = incoming.rank;
        }
    } else {
        merged.insert(incoming.uid, incoming);
    }
}

/// 限流错误对应的重试等待；不是可重试的限流错误时返回 `None`。
fn retry_delay(err: &Error) -> Option<Duration> {
    match err {
        // 10030：同一秒发送太快，跨过秒边界再试
        Error::Send { code: 10030, .. } => Some(SEND_RATE_RETRY_DELAY),
        // 10031：相同内容约 5 秒内不能重复
        Error::Send { code: 10031, .. } => Some(SEND_DUPLICATE_RETRY_DELAY),
        _ => None,
    }
}

/// 发送内容在限流器里的唯一键：普通文本与表情必须带不同的前缀，
/// 否则文本 `emoticon:emoji_1` 会和「无文本大表情 emoji_1」撞在同一个冷却槽里。
fn send_key(text: &str, unique: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        format!("emoticon:{}", unique.trim())
    } else {
        format!("text:{text}")
    }
}

fn take_pending_echo(queue: &mut VecDeque<(String, i64)>, text: &str, now: i64) -> bool {
    queue.retain(|(_, ts)| now - ts < ECHO_TTL_MS);
    let target = text.trim();
    if let Some(index) = queue.iter().position(|(item, _)| item == target) {
        queue.remove(index);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_state_status_text_follows_live_status() {
        let live = RoomInfo {
            live_status: 1,
            ..Default::default()
        };
        assert_eq!(RoomState::new(live).status, "直播中");
        assert_eq!(RoomState::new(RoomInfo::default()).status, "未开播");
    }

    #[test]
    fn echo_queue_matches_exactly_once() {
        let mut queue = VecDeque::new();
        queue.push_back(("你好".to_string(), 1_000));
        assert!(take_pending_echo(&mut queue, " 你好 ", 1_100));
        assert!(queue.is_empty(), "匹配过的回显应被消费掉");
        assert!(!take_pending_echo(&mut queue, "你好", 1_200));
    }

    #[test]
    fn echo_queue_expires_old_entries() {
        let mut queue = VecDeque::new();
        queue.push_back(("过期了".to_string(), 1_000));
        assert!(!take_pending_echo(
            &mut queue,
            "过期了",
            1_000 + ECHO_TTL_MS + 1
        ));
        assert!(queue.is_empty(), "过期条目应被清理");
    }

    #[test]
    fn merge_member_prefers_richer_audience_data() {
        let mut merged = BTreeMap::new();
        merge_member(
            &mut merged,
            AudienceMember {
                rank: 0,
                uid: 42,
                name: "YoiHan".into(),
                face: String::new(),
                score: 0,
                guard_level: 0,
                wealth_level: 0,
                medal: None,
            },
        );
        merge_member(
            &mut merged,
            AudienceMember {
                rank: 3,
                uid: 42,
                name: String::new(),
                face: "https://i0.hdslb.com/bfs/face/a.jpg".into(),
                score: 128_000,
                guard_level: 3,
                wealth_level: 12,
                medal: None,
            },
        );
        let member = merged.get(&42).unwrap();
        assert_eq!(member.name, "YoiHan");
        assert!(member.face.ends_with("a.jpg"));
        assert_eq!(member.score, 128_000);
        assert_eq!(member.guard_level, 3);
        assert_eq!(member.wealth_level, 12);
        assert_eq!(member.rank, 3);
    }

    fn member(uid: u64, score: u64) -> AudienceMember {
        AudienceMember {
            uid,
            name: format!("用户{uid}"),
            score,
            ..Default::default()
        }
    }

    #[test]
    fn fresh_online_roster_wins_over_stale_rest_entries() {
        let rest = (1..=7).map(|uid| member(uid, 0)).collect();
        let roster = CachedRoster {
            members: vec![member(1, 30), member(2, 10), member(3, 0)],
            updated_at: 1_000,
        };
        let members = compose_members(rest, Some(&roster), 2_000);
        let uids: Vec<u64> = members.iter().map(|member| member.uid).collect();
        assert_eq!(uids.len(), 3, "只应显示官方实时在线榜里的 3 个人: {uids:?}");
        assert_eq!(uids, vec![1, 2, 3]);
        // REST 里的贡献值仍然用来补全同一个人
        assert_eq!(members[0].score, 30);
    }

    #[test]
    fn authoritative_empty_roster_clears_the_list() {
        let rest = vec![member(1, 9), member(2, 8)];
        let roster = CachedRoster {
            members: Vec::new(),
            updated_at: 1_000,
        };
        assert!(compose_members(rest, Some(&roster), 2_000).is_empty());
    }

    #[test]
    fn stale_roster_falls_back_to_rest_entries() {
        let rest: Vec<AudienceMember> = (1..=7).map(|uid| member(uid, 0)).collect();
        let roster = CachedRoster {
            members: vec![member(1, 0)],
            updated_at: 0,
        };
        let members = compose_members(rest, Some(&roster), ROSTER_TTL_MS + 1);
        assert_eq!(members.len(), 7);
    }

    #[test]
    fn audience_list_never_exceeds_reported_online_count() {
        let mut members: Vec<AudienceMember> = (1..=7).map(|uid| member(uid, 0)).collect();
        cap_to_online(&mut members, Some(3));
        assert_eq!(members.len(), 3);
        cap_to_online(&mut members, None);
        assert_eq!(members.len(), 3, "没有在线人数时不做截断");
    }

    #[test]
    fn audience_list_excludes_the_anchor() {
        let mut members = vec![member(7, 0), member(8, 0), member(9, 0)];
        remove_anchor(&mut members, 8);
        let uids: Vec<u64> = members.iter().map(|member| member.uid).collect();
        assert_eq!(uids, vec![7, 9]);
        assert_eq!(members[0].rank, 1);
        assert_eq!(members[1].rank, 2);
    }

    #[test]
    fn snapshot_serializes_to_flat_json() {
        let state = RoomState::new(RoomInfo {
            room_id: 12345,
            uname: "测试主播".into(),
            ..Default::default()
        });
        let text = serde_json::to_string(&state).unwrap();
        assert!(text.contains("\"room_id\":12345"));
        assert!(text.contains("\"online\":null"));
    }
    #[test]
    fn retry_delays_match_bilibili_rate_limit_codes() {
        let code = |code| Error::Send {
            code,
            message: String::new(),
        };
        assert_eq!(retry_delay(&code(10030)), Some(SEND_RATE_RETRY_DELAY));
        assert_eq!(retry_delay(&code(10031)), Some(SEND_DUPLICATE_RETRY_DELAY));
        assert_eq!(retry_delay(&code(1003212)), None);
        assert_eq!(retry_delay(&code(-101)), None);
    }

    #[test]
    fn send_key_uses_text_or_emoticon_unique() {
        assert_eq!(send_key("  你好  ", "emoji_1"), "text:你好");
        assert_eq!(send_key("   ", "  emoji_1  "), "emoticon:emoji_1");
        assert_eq!(send_key("", ""), "emoticon:");
        assert_eq!(send_key("emoticon:emoji_1", ""), "text:emoticon:emoji_1");
        assert_ne!(send_key("emoticon:emoji_1", ""), send_key("", "emoji_1"));
    }

    #[test]
    fn send_clock_reserves_and_prunes_duplicate_window() {
        let mut clock = SendClock::default();
        let t0 = Instant::now();
        assert_eq!(clock.wait_for("same", t0), Duration::ZERO);
        clock.reserve("same", t0);
        assert_eq!(clock.recent.len(), 1);
        assert_eq!(clock.wait_for("same", t0), SEND_DUPLICATE_INTERVAL);
        assert_eq!(clock.wait_for("other", t0), SEND_INTERVAL);
        let t1 = t0 + SEND_DUPLICATE_INTERVAL - Duration::from_millis(1);
        assert_eq!(clock.recent.len(), 1);
        clock.prune(t1);
        assert_eq!(clock.recent.len(), 1);
        clock.prune(t0 + SEND_DUPLICATE_INTERVAL);
        assert!(clock.recent.is_empty());
        assert_eq!(
            clock.wait_for("same", t0 + SEND_DUPLICATE_INTERVAL),
            Duration::ZERO
        );
    }

    #[test]
    fn send_clock_release_frees_duplicate_window_until_retry() {
        let mut clock = SendClock::default();
        let t0 = Instant::now();
        clock.reserve("same", t0);
        assert_eq!(clock.wait_for("same", t0), SEND_DUPLICATE_INTERVAL);
        clock.release("same", t0);
        assert!(clock.recent.is_empty());
        // last 仍保留：重试最早也只能在 1.1 秒后，且不会被 5.5 秒冷却挡住。
        assert_eq!(clock.wait_for("same", t0), SEND_INTERVAL);
    }
}
