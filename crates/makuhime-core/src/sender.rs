//! 发送弹幕与登录凭据管理。
//!
//! 发送走官方 msg/send 表单接口，必须带登录 Cookie 与 csrf（即 cookie 里的 bili_jct）。
//! 凭据保存为 0600 的 credentials.json，只在本机使用。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::now_millis;
use crate::config::{SEND_MAX_LENGTH, SendConfig, config_dir};
use crate::error::{Error, Result};
use crate::http::HttpClient;

/// B 站登录凭据（等价于登录态，务必不要外传）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Credentials {
    #[serde(default)]
    pub sessdata: String,
    #[serde(default)]
    pub bili_jct: String,
    #[serde(default)]
    pub dede_user_id: String,
    #[serde(default)]
    pub uname: String,
    #[serde(default)]
    pub face: String,
    #[serde(default)]
    pub saved_at: i64,
}

impl Credentials {
    pub fn path() -> PathBuf {
        config_dir().join("credentials.json")
    }

    pub fn is_valid(&self) -> bool {
        !self.sessdata.trim().is_empty() && !self.bili_jct.trim().is_empty()
    }

    /// 拼成 Cookie 请求头。
    pub fn cookie(&self) -> String {
        let mut parts = vec![
            format!("SESSDATA={}", self.sessdata),
            format!("bili_jct={}", self.bili_jct),
        ];
        if !self.dede_user_id.is_empty() {
            parts.push(format!("DedeUserID={}", self.dede_user_id));
        }
        parts.join("; ")
    }

    /// 从 Cookie 字符串里提取凭据。
    pub fn from_cookie(cookie: &str) -> Self {
        Self {
            sessdata: cookie_value(cookie, "SESSDATA").unwrap_or_default(),
            bili_jct: cookie_value(cookie, "bili_jct").unwrap_or_default(),
            dede_user_id: cookie_value(cookie, "DedeUserID").unwrap_or_default(),
            uname: String::new(),
            face: String::new(),
            saved_at: now_millis(),
        }
    }

    pub fn load() -> Option<Self> {
        let text = std::fs::read_to_string(Self::path()).ok()?;
        serde_json::from_str::<Credentials>(&text)
            .ok()
            .filter(Credentials::is_valid)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        // 先写临时文件再 rename：既避免半截 JSON，也能从一开始就是 0600
        let tmp = path.with_extension("json.tmp");
        {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            use std::io::Write;
            let mut file = options.open(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn clear() -> Result<()> {
        let path = Self::path();
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }
}

fn cookie_value(cookie: &str, name: &str) -> Option<String> {
    cookie.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        if key.trim() == name {
            Some(value.trim().to_string())
        } else {
            None
        }
    })
}

/// 表情标记最多这么长（B 站的表情名都远小于这个数）。
const EMOTE_TOKEN_MAX_CHARS: usize = 30;

/// `[表情]` 标记的长度（含方括号）；不是表情标记时返回 `None`。
fn emote_token_len(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'[') {
        return None;
    }
    let end_limit = (start + EMOTE_TOKEN_MAX_CHARS + 2).min(chars.len());
    for (end, ch) in chars.iter().enumerate().take(end_limit).skip(start + 1) {
        match *ch {
            ']' => return (end > start + 1).then_some(end - start + 1),
            // 中间又冒出方括号，说明这不是一个合法表情标记
            '[' => return None,
            _ => {}
        }
    }
    None
}

/// Unicode 16 的 East Asian Width 为 W/F 的码点区间。
///
/// 服务端按显示宽度算弹幕长度：ASCII 与半角符号 1，汉字 / 全角字符 / emoji 2。
/// `[滑稽]` 这类表情标记不是整体算 1，而是逐个字符累加：`[`1 + 滑2 + 稽2 + `]`1 = 6。
/// 这里直接按 Unicode 表判断，避免把某个汉字或 emoji 误当成 1 而多发导致被服务端拒绝。
const WIDE_RANGES: &[(u32, u32)] = &[
    (0x1100, 0x115F),
    (0x231A, 0x231B),
    (0x2329, 0x232A),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2630, 0x2637),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x268A, 0x268F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
    (0x2E80, 0x2E99),
    (0x2E9B, 0x2EF3),
    (0x2F00, 0x2FD5),
    (0x2FF0, 0x303E),
    (0x3041, 0x3096),
    (0x3099, 0x30FF),
    (0x3105, 0x312F),
    (0x3131, 0x318E),
    (0x3190, 0x31E5),
    (0x31EF, 0x321E),
    (0x3220, 0x3247),
    (0x3250, 0xA48C),
    (0xA490, 0xA4C6),
    (0xA960, 0xA97C),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFAFF),
    (0xFE10, 0xFE19),
    (0xFE30, 0xFE52),
    (0xFE54, 0xFE66),
    (0xFE68, 0xFE6B),
    (0xFF01, 0xFF60),
    (0xFFE0, 0xFFE6),
    (0x16FE0, 0x16FE4),
    (0x16FF0, 0x16FF1),
    (0x17000, 0x187F7),
    (0x18800, 0x18CD5),
    (0x18CFF, 0x18D08),
    (0x1AFF0, 0x1AFF3),
    (0x1AFF5, 0x1AFFB),
    (0x1AFFD, 0x1AFFE),
    (0x1B000, 0x1B122),
    (0x1B132, 0x1B132),
    (0x1B150, 0x1B152),
    (0x1B155, 0x1B155),
    (0x1B164, 0x1B167),
    (0x1B170, 0x1B2FB),
    (0x1D300, 0x1D356),
    (0x1D360, 0x1D376),
    (0x1F004, 0x1F004),
    (0x1F0CF, 0x1F0CF),
    (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A),
    (0x1F200, 0x1F202),
    (0x1F210, 0x1F23B),
    (0x1F240, 0x1F248),
    (0x1F250, 0x1F251),
    (0x1F260, 0x1F265),
    (0x1F300, 0x1F320),
    (0x1F32D, 0x1F335),
    (0x1F337, 0x1F37C),
    (0x1F37E, 0x1F393),
    (0x1F3A0, 0x1F3CA),
    (0x1F3CF, 0x1F3D3),
    (0x1F3E0, 0x1F3F0),
    (0x1F3F4, 0x1F3F4),
    (0x1F3F8, 0x1F43E),
    (0x1F440, 0x1F440),
    (0x1F442, 0x1F4FC),
    (0x1F4FF, 0x1F53D),
    (0x1F54B, 0x1F54E),
    (0x1F550, 0x1F567),
    (0x1F57A, 0x1F57A),
    (0x1F595, 0x1F596),
    (0x1F5A4, 0x1F5A4),
    (0x1F5FB, 0x1F64F),
    (0x1F680, 0x1F6C5),
    (0x1F6CC, 0x1F6CC),
    (0x1F6D0, 0x1F6D2),
    (0x1F6D5, 0x1F6D7),
    (0x1F6DC, 0x1F6DF),
    (0x1F6EB, 0x1F6EC),
    (0x1F6F4, 0x1F6FC),
    (0x1F7E0, 0x1F7EB),
    (0x1F7F0, 0x1F7F0),
    (0x1F90C, 0x1F93A),
    (0x1F93C, 0x1F945),
    (0x1F947, 0x1F9FF),
    (0x1FA70, 0x1FA7C),
    (0x1FA80, 0x1FA89),
    (0x1FA8F, 0x1FAC6),
    (0x1FACE, 0x1FADC),
    (0x1FADF, 0x1FAE9),
    (0x1FAF0, 0x1FAF8),
    (0x20000, 0x2FFFD),
    (0x30000, 0x3FFFD),
];

/// 单个 Unicode 字符在弹幕长度里的权重（1 或 2）。
pub fn char_width(ch: char) -> usize {
    let cp = ch as u32;
    let mut low = 0usize;
    let mut high = WIDE_RANGES.len();
    while low < high {
        let mid = (low + high) / 2;
        let (start, end) = WIDE_RANGES[mid];
        if cp < start {
            high = mid;
        } else if cp > end {
            low = mid + 1;
        } else {
            return 2;
        }
    }
    1
}

/// 弹幕的显示宽度：B 站服务端实际使用的长度口径。
///
/// 实测（真实账号在非房主的在播房间 `1718159119`，`dm_config.length = 80`）：
/// - 40 个汉字（宽度 80）通过，41 个汉字（宽度 82）返回 `1003212 超出限制长度`；
/// - 80 个 ASCII（宽度 80）通过，81 个失败；
/// - 40 个全角字符 / emoji（宽度 80）通过，41 个失败；
/// - 13 个 `[滑稽]`（宽度 78）+ 2 个 ASCII = 80 通过；再加 1 个 ASCII = 81 失败。
pub fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// 超过 `cap` 就提前停止的显示宽度扫描，避免为超长输入把整段字符都算完。
fn display_width_capped(text: &str, cap: usize) -> usize {
    let mut width = 0usize;
    for ch in text.chars() {
        width = width.saturating_add(char_width(ch));
        if width > cap {
            break;
        }
    }
    width
}

/// 一次输入最多拆成这么多条弹幕（防止把一整本书粘进来刷屏）。
/// 这里按显示宽度计，与前端 `CHAT_TOTAL_MAX` 保持一致。
pub const CHAT_TOTAL_MAX: usize = 2000;

/// 一次最多拆成多少条弹幕；配合单次总宽度 2000，防止极小单条上限时
/// 一次请求塞入上千个后台任务。
pub const CHAT_MAX_CHUNKS: usize = 64;

/// 整段输入的本地校验（按显示宽度算）。
///
/// 单条弹幕仍然受 [validate] 的 `max_length` 约束；
/// 这个函数只负责「整段输入是不是一个正常人可以一次贴进来的量」。
pub fn validate_total(text: &str) -> Result<()> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(Error::Send {
            code: -1,
            message: "弹幕内容不能为空".into(),
        });
    }
    let width = display_width_capped(trimmed, CHAT_TOTAL_MAX);
    if width > CHAT_TOTAL_MAX {
        return Err(Error::Send {
            code: -2,
            message: format!(
                "一次最多发送 {CHAT_TOTAL_MAX} 字宽（汉字/全角/emoji 算 2，ASCII 算 1），当前超过 {CHAT_TOTAL_MAX} 字宽"
            ),
        });
    }
    Ok(())
}

/// 把长文本拆成 B 站能接受的多条弹幕。
///
/// 每个分片按显示宽度 `max_units` 切分（并收拢到服务端硬上限 [SEND_MAX_LENGTH]），
/// 不会把 `[表情]` 标记拆成半截。单个表情标记自身就超过上限时不会拆开它，
/// 后续 [validate] 会明确报错，而不是发出半截标记。
pub fn split_batches(text: &str, max_units: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let limit = max_units.clamp(1, SEND_MAX_LENGTH);
    let chars: Vec<char> = trimmed.chars().collect();
    let mut batches = Vec::new();
    let mut current = String::new();
    let mut width = 0;
    let mut index = 0;
    while index < chars.len() {
        let token_len = emote_token_len(&chars, index).unwrap_or(1);
        let token_width: usize = chars[index..index + token_len]
            .iter()
            .map(|ch| char_width(*ch))
            .sum();
        if !current.is_empty() && width + token_width > limit {
            // 连续的空白可能在两个分片边界之间单独攒成一片；整片 trim 后为空
            // 会被服务端判成「弹幕内容不能为空」，这里直接丢掉。
            if current.trim().is_empty() {
                current.clear();
            } else {
                batches.push(std::mem::take(&mut current));
            }
            width = 0;
        }
        current.extend(chars[index..index + token_len].iter());
        width += token_width;
        index += token_len;
    }
    if !current.is_empty() && !current.trim().is_empty() {
        batches.push(current);
    }
    batches
}

/// 发送前校验所有分片：任何一片超限（例如单条上限调到 1、内容里却有宽度 2 的
/// emoji / `[滑稽]`）都在发出第一条之前拒绝，避免「发出去一半才报错」。
pub fn validate_batches(chunks: &[String], config: &SendConfig) -> Result<()> {
    if chunks.len() > CHAT_MAX_CHUNKS {
        return Err(Error::Send {
            code: -2,
            message: format!(
                "一次最多拆成 {CHAT_MAX_CHUNKS} 条发送，当前需要 {} 条；请减少内容或调大单条上限",
                chunks.len()
            ),
        });
    }
    for chunk in chunks {
        validate(chunk, config)?;
    }
    Ok(())
}

/// 发送前能本地发现的错误就不打网络请求。
pub fn validate(text: &str, config: &SendConfig) -> Result<()> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(Error::Send {
            code: -1,
            message: "弹幕内容不能为空".into(),
        });
    }
    let limit = config.max_length.clamp(1, SEND_MAX_LENGTH);
    let width = display_width_capped(trimmed, limit);
    if width > limit {
        return Err(Error::Send {
            code: -2,
            message: format!(
                "弹幕最多 {limit} 字宽（ASCII 算 1，汉字/全角/emoji 算 2，[表情] 按字符累加），当前超过 {limit} 字宽"
            ),
        });
    }
    Ok(())
}

/// 表情标识的最大字符数（`emoticon_unique` 只用于无文本兜底和本地限流 key）。
pub const EMOTICON_UNIQUE_MAX_CHARS: usize = 128;

/// 表情图片 URL 的最大字符数（只用于本地回显，不发给 B 站）。
pub const EMOTICON_URL_MAX_CHARS: usize = 2048;

/// 表情请求的公共本地校验，发送前和 HTTP 层各调用一次。
/// 表情文本也是弹幕，必须服从当前配置的单条 `max_length`（不会超过服务端 80 字宽）。
pub fn validate_emoticon(unique: &str, text: &str, max_length: usize) -> Result<()> {
    let text = text.trim();
    let unique = unique.trim();
    if text.is_empty() && unique.is_empty() {
        return Err(Error::Send {
            code: -1,
            message: "这个表情没有可发送的内容".into(),
        });
    }
    let limit = max_length.clamp(1, SEND_MAX_LENGTH);
    if display_width_capped(text, limit) > limit {
        return Err(Error::Send {
            code: -1,
            message: format!("表情文本过长（最多 {limit} 字宽）"),
        });
    }
    if unique.chars().count() > EMOTICON_UNIQUE_MAX_CHARS {
        return Err(Error::Send {
            code: -2,
            message: format!("表情标识过长（最多 {EMOTICON_UNIQUE_MAX_CHARS} 个字符）"),
        });
    }
    Ok(())
}

/// 弹幕发送接口（唯一的发送入口，表情也走这里）。
const SEND_URL: &str = "https://api.live.bilibili.com/msg/send";

/// 弹幕发送接口的公共表单。
///
/// 字段照官方网页的请求拼：除了 B 站必须的那几个，还补上 `reply_mid` / `jumpfrom` /
/// `web_location` / `statistics`。这几个值本身不参与业务，但和 WBI 签名一起构成
/// 「这是一次正常的网页发送」的请求形状——见 [send_emoticon] 的说明。
fn base_form(
    credentials: &Credentials,
    room_id: u64,
    config: &SendConfig,
    msg: &str,
) -> Vec<(String, String)> {
    [
        ("color", config.color.to_string()),
        ("fontsize", config.font_size.to_string()),
        ("mode", config.mode.to_string()),
        ("msg", msg.trim().to_string()),
        ("roomid", room_id.to_string()),
        ("rnd", now_millis().to_string()),
        ("bubble", "0".to_string()),
        ("csrf", credentials.bili_jct.clone()),
        ("csrf_token", credentials.bili_jct.clone()),
        ("reply_mid", "0".to_string()),
        ("jumpfrom", "0".to_string()),
        ("web_location", "444.8".to_string()),
        ("statistics", r#"{"appId":100,"platform":5}"#.to_string()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_string(), value))
    .collect()
}

/// 发送一条弹幕。
///
/// 正文里可以直接写表情文本（`[滑稽]`、`[doge_金箍]` 这种），B 站会自己认；
/// 前提是这次请求带 WBI 签名，见 [send_emoticon]。
pub async fn send_danmaku(
    http: &HttpClient,
    credentials: &Credentials,
    room_id: u64,
    text: &str,
    config: &SendConfig,
) -> Result<()> {
    validate(text, config)?;
    if !credentials.is_valid() {
        return Err(Error::NotLoggedIn);
    }
    http.set_cookie(credentials.cookie());

    let form = base_form(credentials, room_id, config, text);
    let value = http.post_form_signed(SEND_URL, &form).await?;
    check_send_response(&value)
}

/// 发送一条表情弹幕。
///
/// **有文本就按文本发**，让 B 站服务端自己去认表情。这条路能走通的关键是
/// **请求必须带 WBI 签名**（[HttpClient::post_form_signed]）：实测同一个账号、
/// 同一个房间、同一条 `[滑稽]`——
///
/// - 不带 `wts` / `w_rid`：`code=0` 但历史里 `dm_type=0`、`emots=null`，
///   直播间（官方网页 / 手机 / 本客户端）都只显示 `[滑稽]` 这串字；
/// - 带上签名：历史里出现 `emots={"[滑稽]": "emoji_219"}`，各端都渲染成表情图。
///
/// 也就是旧版「只发文本就够了」的结论不成立：它当时缺少签名，所以永远不展开。
/// 现在的组合是「文本 + WBI 签名 + 网页字段」，B 站认哪些表情由它自己的白名单决定
/// （老牌小黄脸如 `[滑稽]` / `[笑哭]` / `[吃瓜]` 都认；部分新表情、`tv_` 系列、
/// IP 联动与装扮包不认，只能在本客户端内用本地表情目录兜底渲染）。
///
/// 反过来，客户端自己拼 `dm_type=1` + `emoticon_unique` 依然一律 `10203
/// 表情发送失败`（换 `emoticonOptions`、snake/camel、带 `emoticon_id` 都一样），
/// 只有官方客户端那条链路能发大表情。所以这里只在「连文本都没有」时才退回 `dm_type=1`。
pub async fn send_emoticon(
    http: &HttpClient,
    credentials: &Credentials,
    room_id: u64,
    unique: &str,
    text: &str,
    id: u64,
    config: &SendConfig,
) -> Result<()> {
    let text = text.trim();
    let unique = unique.trim();
    // 表情文本来自 B 站面板（形如 `[紫罗兰永恒花园_明白]`），走服务端同一条显示宽度限制；
    // 仍然给个上限，别让畸形请求把整条表单撑大。
    validate_emoticon(unique, text, config.max_length)?;
    if !credentials.is_valid() {
        return Err(Error::NotLoggedIn);
    }
    http.set_cookie(credentials.cookie());

    let mut form = base_form(credentials, room_id, config, text);
    if text.is_empty() {
        // 兜底路径：没有任何文本的表情，只能靠标识让 B 站认出来
        form.push(("dm_type".to_string(), "1".to_string()));
        form.push(("emoticon_unique".to_string(), unique.to_string()));
        if id > 0 {
            form.push(("emoticon_id".to_string(), id.to_string()));
        }
    }
    let value = http.post_form_signed(SEND_URL, &form).await?;
    if let Err(err) = check_send_response(&value) {
        // 表情这条链路依赖 B 站对签名 / 表情文本的解释，失败时留下现场
        tracing::warn!(
            room_id,
            unique,
            sticker = text.is_empty(),
            %err,
            "表情发送失败"
        );
        return Err(err);
    }
    Ok(())
}

fn check_send_response(value: &Value) -> Result<()> {
    let code = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code == 0 {
        return Ok(());
    }
    let raw = value
        .get("message")
        .or_else(|| value.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("未知错误");
    Err(Error::Send {
        code,
        message: explain(code, raw),
    })
}

/// 把 B 站错误码翻译成能直接展示的中文。
pub fn explain(code: i64, raw: &str) -> String {
    let known = match code {
        -101 => "账号未登录或登录已过期，请重新扫码登录",
        -111 => "csrf 校验失败，请重新登录",
        -400 => "请求参数有问题，请检查房间号",
        -403 => "被 B 站风控拦截，稍后再试",
        10030 => "发送太频繁（同一秒只能发 1 条），请稍后再试",
        10031 => "相同内容发送太频繁，请等待约 5 秒后再试",
        10032 | 1003212 => "弹幕超出长度限制（最多 80 字宽）",
        10024 => "你已被禁言",
        10203 => "B 站只接受官方客户端发送这类大表情（表情发送失败）",
        10026 => "账号存在风险，暂时不能发送",
        _ => return format!("{raw}（code={code}）"),
    };
    known.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_credentials_from_cookie() {
        let creds = Credentials::from_cookie(
            "buvid3=x; SESSDATA=abc%2C123; bili_jct=deadbeef; DedeUserID=12345",
        );
        assert_eq!(creds.sessdata, "abc%2C123");
        assert_eq!(creds.bili_jct, "deadbeef");
        assert_eq!(creds.dede_user_id, "12345");
        assert!(creds.is_valid());
        assert_eq!(
            creds.cookie(),
            "SESSDATA=abc%2C123; bili_jct=deadbeef; DedeUserID=12345"
        );
    }

    #[test]
    fn empty_credentials_are_invalid() {
        assert!(!Credentials::default().is_valid());
        let partial = Credentials {
            sessdata: "x".into(),
            ..Default::default()
        };
        assert!(!partial.is_valid());
    }

    #[test]
    fn counts_display_width_like_the_server() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("你好"), 4);
        assert_eq!(display_width("😀"), 2);
        // 表情标记不是整体算 1，而是按字符累加：[ 1 + 滑 2 + 稽 2 + ] 1 = 6
        assert_eq!(display_width("[滑稽]"), 6);
        assert_eq!(display_width("[abc]"), 5);
        assert_eq!(display_width(&"😀".repeat(40)), 80);
        assert_eq!(display_width(&"Ａ".repeat(40)), 80);
    }

    #[test]
    fn validates_width_and_emptiness() {
        let config = SendConfig::default();
        assert!(validate("你好", &config).is_ok());
        assert!(validate("   ", &config).is_err());
        assert!(validate(&"a".repeat(80), &config).is_ok());
        assert!(validate(&"a".repeat(81), &config).is_err());
        assert!(validate(&"字".repeat(40), &config).is_ok());
        assert!(validate(&"字".repeat(41), &config).is_err());
        assert!(validate(&format!("{}aa", "字".repeat(39)), &config).is_ok());
        assert!(validate(&format!("{}aaa", "字".repeat(39)), &config).is_err());
        // 13 个 [滑稽] 宽 78，再加 2 个 ASCII 正好 80；多 1 个就超
        let thirteen = format!("{}aa", "[滑稽]".repeat(13));
        assert!(validate(&thirteen, &config).is_ok());
        assert!(validate(&format!("{}aaa", "[滑稽]".repeat(13)), &config).is_err());
    }

    #[test]
    fn splits_long_text_by_display_width() {
        let batches = split_batches(&"a".repeat(161), SEND_MAX_LENGTH);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].chars().count(), 80);
        assert_eq!(batches[1].chars().count(), 80);
        assert_eq!(batches[2].chars().count(), 1);
        assert_eq!(batches.concat(), "a".repeat(161));

        // 45 个汉字宽 90 → 40 + 5
        let han = "字".repeat(45);
        let batches = split_batches(&han, SEND_MAX_LENGTH);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].chars().count(), 40);
        assert_eq!(batches[1].chars().count(), 5);
        assert_eq!(batches.concat(), han);
    }

    #[test]
    fn keeps_short_text_in_one_batch() {
        assert_eq!(split_batches("你好", 20), vec!["你好"]);
        assert!(split_batches("   ", 20).is_empty());
    }

    #[test]
    fn splits_emote_chains_without_breaking_tokens() {
        // 14 个 [滑稽] 宽 84，按 80 拆成 13 个 + 1 个，且不能拆开表情标记
        let text = "[滑稽]".repeat(14);
        let batches = split_batches(&text, SEND_MAX_LENGTH);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches.concat(), text);
        for batch in &batches {
            assert!(display_width(batch) <= SEND_MAX_LENGTH);
            assert_eq!(batch.matches('[').count(), batch.matches(']').count());
        }
        assert_eq!(batches[0].matches("[滑稽]").count(), 13);
        assert_eq!(batches[1].matches("[滑稽]").count(), 1);
    }

    #[test]
    fn splits_mixed_text_by_display_width() {
        let text = format!("开头{}", "[doge]".repeat(20));
        let batches = split_batches(&text, SEND_MAX_LENGTH);
        assert_eq!(batches.concat(), text);
        for batch in &batches {
            assert!(display_width(batch) <= SEND_MAX_LENGTH);
            assert_eq!(batch.matches('[').count(), batch.matches(']').count());
        }
        assert_eq!(batches.len(), 2);
    }

    #[test]
    fn rejects_absurdly_long_total_input() {
        let err = validate_total(&"a".repeat(CHAT_TOTAL_MAX + 1)).unwrap_err();
        match err {
            Error::Send { code, message } => {
                assert_eq!(code, -2);
                assert!(message.contains(&CHAT_TOTAL_MAX.to_string()));
            }
            other => panic!("错误类型不对: {other:?}"),
        }
        assert!(validate_total(&"a".repeat(CHAT_TOTAL_MAX)).is_ok());
        // 显示宽度把汉字算 2：1001 个汉字已经超过 2000 字宽
        assert!(validate_total(&"字".repeat(CHAT_TOTAL_MAX / 2)).is_ok());
        assert!(validate_total(&"字".repeat(CHAT_TOTAL_MAX / 2 + 1)).is_err());
    }

    #[test]
    fn rejects_batches_with_oversize_token_before_sending() {
        let config = SendConfig {
            max_length: 1,
            ..Default::default()
        };
        let batches = split_batches("a😀", config.max_length);
        assert_eq!(batches, vec!["a", "😀"]);
        let err = validate_batches(&batches, &config).unwrap_err();
        match err {
            Error::Send { message, .. } => assert!(message.contains("最多 1 字宽")),
            other => panic!("错误类型不对: {other:?}"),
        }
        let config = SendConfig {
            max_length: 2,
            ..Default::default()
        };
        let batches = split_batches("ab[滑稽]", config.max_length);
        assert_eq!(batches, vec!["ab", "[滑稽]"]);
        assert!(validate_batches(&batches, &config).is_err());
    }

    #[test]
    fn rejects_too_many_batches() {
        let config = SendConfig {
            max_length: 1,
            ..Default::default()
        };
        let batches = split_batches(&"a".repeat(CHAT_MAX_CHUNKS + 1), 1);
        assert_eq!(batches.len(), CHAT_MAX_CHUNKS + 1);
        let err = validate_batches(&batches, &config).unwrap_err();
        match err {
            Error::Send { message, .. } => assert!(message.contains("最多拆成")),
            other => panic!("错误类型不对: {other:?}"),
        }
    }

    #[test]
    fn validates_emoticon_inputs() {
        assert!(validate_emoticon("emoji_1", "[滑稽]", SEND_MAX_LENGTH).is_ok());
        assert!(validate_emoticon("", "", SEND_MAX_LENGTH).is_err());
        assert!(
            validate_emoticon(
                &"x".repeat(EMOTICON_UNIQUE_MAX_CHARS + 1),
                "",
                SEND_MAX_LENGTH
            )
            .is_err()
        );
        assert!(validate_emoticon("emoji_1", &"a".repeat(81), SEND_MAX_LENGTH).is_err());
        // 当前配置的单条上限比 80 更小时，表情文本同样要服从。
        assert!(validate_emoticon("emoji_1", &"a".repeat(21), 20).is_err());
        assert!(validate_emoticon("emoji_1", &"a".repeat(20), 20).is_ok());
    }

    #[test]
    fn split_batches_never_emits_whitespace_only_chunks() {
        let text = format!("a{}b", " ".repeat(160));
        let batches = split_batches(&text, 80);
        assert!(!batches.is_empty());
        assert!(batches.iter().all(|batch| !batch.trim().is_empty()));
        let config = SendConfig::default();
        validate_batches(&batches, &config).unwrap();
    }

    #[test]
    fn explains_known_codes() {
        assert!(explain(-101, "x").contains("登录"));
        assert!(explain(10030, "x").contains("同一秒"));
        assert!(explain(10031, "x").contains("相同内容"));
        assert!(explain(1003212, "x").contains("超出长度"));
        assert!(explain(10032, "x").contains("超出长度"));
        assert!(explain(10203, "表情发送失败~").contains("官方客户端"));
        assert_eq!(explain(9999, "服务异常"), "服务异常（code=9999）");
    }

    #[test]
    fn sends_emotes_by_their_text() {
        // 有文本的表情按文本发（签名后才由 B 站服务端展开成表情），不带 dm_type
        let form = base_form(&Credentials::default(), 1, &SendConfig::default(), "[滑稽]");
        assert!(form.iter().any(|(k, v)| k == "msg" && v == "[滑稽]"));
        assert!(!form.iter().any(|(k, _)| k == "dm_type"));
    }

    #[test]
    fn carries_web_fields_the_signature_expects() {
        // 表单形状要跟官方网页一致：签名覆盖这些字段，少一个就可能被判成非常规请求
        let creds = Credentials {
            sessdata: "s".into(),
            bili_jct: "j".into(),
            ..Default::default()
        };
        let form = base_form(&creds, 42, &SendConfig::default(), "hi");
        let get = |key: &str| form.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        assert_eq!(get("roomid").as_deref(), Some("42"));
        assert_eq!(get("csrf").as_deref(), Some("j"));
        assert_eq!(get("csrf_token").as_deref(), Some("j"));
        assert_eq!(get("reply_mid").as_deref(), Some("0"));
        assert_eq!(get("jumpfrom").as_deref(), Some("0"));
        assert_eq!(get("web_location").as_deref(), Some("444.8"));
        assert_eq!(
            get("statistics").as_deref(),
            Some(r#"{"appId":100,"platform":5}"#)
        );
    }

    #[test]
    fn send_response_ok_and_error() {
        assert!(check_send_response(&serde_json::json!({"code": 0})).is_ok());
        let err = check_send_response(&serde_json::json!({"code": 10031, "message": "frequent"}))
            .unwrap_err();
        match err {
            Error::Send { code, message } => {
                assert_eq!(code, 10031);
                assert!(message.contains("频繁"));
            }
            other => panic!("错误类型不对: {other:?}"),
        }
    }
}
