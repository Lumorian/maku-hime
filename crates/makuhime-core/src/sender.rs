//! 发送弹幕与登录凭据管理。
//!
//! 发送走官方 msg/send 表单接口，必须带登录 Cookie 与 csrf（即 cookie 里的 bili_jct）。
//! 凭据保存为 0600 的 credentials.json，只在本机使用。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::now_millis;
use crate::config::{SendConfig, config_dir};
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

/// B 站服务端单条弹幕的**原始字符**上限。
///
/// 实测（真实房间 1813444381，每 7 秒一条）：
/// - 13 个 `[滑稽]`（52 字符）+ 2 个字 = 54 字符：通过；
/// - 13 个 `[滑稽]` + 3 个字 = 55 字符、14 个表情（56 字符）：`1003212 超出限制长度`。
///
/// 也就是表情在显示上算 1 个字，但**原始字符照样占位**：一条消息能塞几个表情
/// 是被这个上限卡住的（`[滑稽]` 占 4 个字符，所以一条最多十三个）。
pub const CHAT_RAW_MAX: usize = 54;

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

/// 弹幕的「显示长度」：`[表情]` 记 1 个字，其他字符各记 1 个字。
///
/// 这就是官方输入框 `n/20` 的口径：`[滑稽][滑稽][滑稽]` 是 3 个字，不是 18 个。
/// 旧实现按原始字符数算，导致插几个表情就顶满 20 字上限。
pub fn display_len(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut count = 0;
    let mut index = 0;
    while index < chars.len() {
        match emote_token_len(&chars, index) {
            Some(len) => {
                count += 1;
                index += len;
            }
            None => {
                count += 1;
                index += 1;
            }
        }
    }
    count
}

/// 一次输入最多拆成这么多条弹幕（防止把一整本书粘进来刷屏）。
pub const CHAT_TOTAL_MAX: usize = 2000;

/// 整段输入的原始字符上限。表情标记本身也占字符，长表情一多时
/// 显示长度还没到上限，原始字符就会先撑爆请求体。
pub const CHAT_TOTAL_RAW_MAX: usize = 8000;

/// 整段输入的本地校验（按「显示长度」算，表情算 1 个字）。
///
/// 单条弹幕仍然受 [validate] 的 `max_length` 与 [CHAT_RAW_MAX] 约束；
/// 这个函数只负责「整段输入是不是一个正常人可以一次贴进来的量」。
pub fn validate_total(text: &str) -> Result<()> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(Error::Send {
            code: -1,
            message: "弹幕内容不能为空".into(),
        });
    }
    let units = display_len(trimmed);
    if units > CHAT_TOTAL_MAX {
        return Err(Error::Send {
            code: -2,
            message: format!(
                "一次最多发送 {CHAT_TOTAL_MAX} 个字（会自动拆成多条），当前 {units} 个字"
            ),
        });
    }
    let raw = trimmed.chars().count();
    if raw > CHAT_TOTAL_RAW_MAX {
        return Err(Error::Send {
            code: -2,
            message: format!(
                "一次最多发送 {CHAT_TOTAL_RAW_MAX} 个字符（表情本身也占字符），当前 {raw} 个"
            ),
        });
    }
    Ok(())
}

/// 把长文本拆成 B 站能接受的多条弹幕。
///
/// 每个分片同时满足两个上限：显示长度 `max_units`（`[表情]` 算 1 个字）
/// 与原始字符 [CHAT_RAW_MAX]。切分时不会把 `[表情]` 标记拆成半截。
pub fn split_batches(text: &str, max_units: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let max_units = max_units.max(1);
    let chars: Vec<char> = trimmed.chars().collect();
    let mut batches = Vec::new();
    let mut current = String::new();
    let mut units = 0;
    let mut raw = 0;
    let mut index = 0;
    while index < chars.len() {
        let token_len = emote_token_len(&chars, index).unwrap_or(1);
        // 表情算 1 个字；普通字符与表情标记都按原始字符数占位
        let token_units = 1;
        if !current.is_empty()
            && (units + token_units > max_units || raw + token_len > CHAT_RAW_MAX)
        {
            batches.push(std::mem::take(&mut current));
            units = 0;
            raw = 0;
        }
        current.extend(chars[index..index + token_len].iter());
        units += token_units;
        raw += token_len;
        index += token_len;
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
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
    let length = display_len(trimmed);
    if length > config.max_length {
        return Err(Error::Send {
            code: -2,
            message: format!(
                "弹幕最多 {} 个字（表情算 1 个字），当前 {} 个字",
                config.max_length, length
            ),
        });
    }
    // 表情虽然只算 1 个字，原始字符照样占位：B 站按字符数也有硬上限
    let raw = trimmed.chars().count();
    if raw > CHAT_RAW_MAX {
        return Err(Error::Send {
            code: -2,
            message: format!(
                "一条弹幕最多 {CHAT_RAW_MAX} 个字符（表情本身也占字符），当前 {raw} 个；少放几个表情试试"
            ),
        });
    }
    Ok(())
}

/// 表情文本的硬上限（表情名本身远小于这个数，这里跟 B 站的原始字符上限对齐）。
const EMOTE_TEXT_MAX_CHARS: usize = CHAT_RAW_MAX;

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
    if text.is_empty() && unique.is_empty() {
        return Err(Error::Send {
            code: -1,
            message: "这个表情没有可发送的内容".into(),
        });
    }
    // 表情文本来自 B 站面板（形如 `[紫罗兰永恒花园_明白]`），长度不受 20 字限制；
    // 但仍然给个上限，别让畸形请求把整条表单撑大。
    if text.chars().count() > EMOTE_TEXT_MAX_CHARS {
        return Err(Error::Send {
            code: -1,
            message: format!("表情文本过长（最多 {EMOTE_TEXT_MAX_CHARS} 个字符）"),
        });
    }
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
        10030 => "弹幕包含敏感词或已被拦截",
        10031 => "发送太频繁，请稍后再试",
        10032 => "弹幕长度超出限制",
        10024 => "你已被禁言",
        10203 => "B 站只接受官方客户端发送这类大表情（表情发送失败）",
        10026 => "账号存在风险，暂时不能发送",
        1003212 => "内容与上一条过于相似",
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
    fn validates_length_and_emptiness() {
        let config = SendConfig::default();
        assert!(validate("你好", &config).is_ok());
        assert!(validate("   ", &config).is_err());
        assert!(validate(&"字".repeat(21), &config).is_err());
        assert!(validate(&"字".repeat(20), &config).is_ok());
    }

    #[test]
    fn splits_long_text_into_display_sized_batches() {
        let text = "字".repeat(45);
        let batches = split_batches(&text, 20);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].chars().count(), 20);
        assert_eq!(batches[1].chars().count(), 20);
        assert_eq!(batches[2].chars().count(), 5);
        assert_eq!(batches.concat(), text);
    }

    #[test]
    fn keeps_short_text_in_one_batch() {
        assert_eq!(split_batches("你好", 20), vec!["你好"]);
        assert!(split_batches("   ", 20).is_empty());
    }

    #[test]
    fn splits_emote_chains_without_breaking_tokens_or_raw_limit() {
        // 14 个 [滑稽]：显示长度只有 14，但原始 56 个字符超过 B 站 54 的上限，
        // 必须拆成两批，且不能把任何一个表情标记拆成半截。
        let text = "[滑稽]".repeat(14);
        let batches = split_batches(&text, 20);
        assert!(batches.len() >= 2, "超过原始字符上限时应分批");
        assert_eq!(batches.concat(), text);
        for batch in &batches {
            assert!(display_len(batch) <= 20);
            assert!(batch.chars().count() <= CHAT_RAW_MAX);
            // 不能把 [滑稽] 拆成半截：方括号必须成对出现
            assert_eq!(batch.matches('[').count(), batch.matches(']').count());
        }
        assert_eq!(
            batches
                .iter()
                .map(|batch| display_len(batch))
                .sum::<usize>(),
            14
        );
    }

    #[test]
    fn splits_mixed_text_by_both_limits() {
        let text = format!("开头{}", "[doge]".repeat(20));
        let batches = split_batches(&text, 20);
        assert_eq!(batches.concat(), text);
        for batch in &batches {
            assert!(display_len(batch) <= 20);
            assert!(batch.chars().count() <= CHAT_RAW_MAX);
        }
    }

    #[test]
    fn rejects_absurdly_long_total_input() {
        let err = validate_total(&"字".repeat(CHAT_TOTAL_MAX + 1)).unwrap_err();
        match err {
            Error::Send { code, message } => {
                assert_eq!(code, -2);
                assert!(message.contains(&CHAT_TOTAL_MAX.to_string()));
            }
            other => panic!("错误类型不对: {other:?}"),
        }
        assert!(validate_total(&"字".repeat(CHAT_TOTAL_MAX)).is_ok());
    }

    #[test]
    fn counts_emote_tokens_as_one_char() {
        // 官方口径：一个 [表情] 算 1 个字，所以 20 个表情正好顶满 20 字
        assert_eq!(display_len("[滑稽]"), 1);
        assert_eq!(display_len("[滑稽][滑稽][滑稽]"), 3);
        assert_eq!(display_len("好[滑稽]耶"), 3);
        // 不是表情标记的方括号按普通字符算：[ 和 a 各算 1，后面的 [b] 仍是表情
        assert_eq!(display_len("[未闭合"), 4);
        assert_eq!(display_len("[]"), 2);
        assert_eq!(display_len("[a[b]"), 3);
    }

    #[test]
    fn rejects_emote_chains_only_at_the_bilibili_raw_limit() {
        let config = SendConfig::default();
        // 13 个表情 = 13 个字（远小于 20），原始 65 个字符也还在 B 站上限内
        assert!(validate(&"[滑稽]".repeat(13), &config).is_ok());
        // 14 个表情：显示长度只有 14 个字，但原始 70 个字符超过 B 站上限
        let err = validate(&"[滑稽]".repeat(14), &config).unwrap_err();
        match err {
            Error::Send { code, message } => {
                assert_eq!(code, -2);
                assert!(
                    message.contains(&CHAT_RAW_MAX.to_string()),
                    "错误里要写清字符上限"
                );
            }
            other => panic!("错误类型不对: {other:?}"),
        }
    }

    #[test]
    fn explains_known_codes() {
        assert!(explain(-101, "x").contains("登录"));
        assert!(explain(10031, "x").contains("频繁"));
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
