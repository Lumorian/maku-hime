//! 直播间信息与弹幕服务器发现。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::http::HttpClient;
use crate::model::User;

/// 直播间基础信息（能匿名拿到的部分）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct RoomInfo {
    pub room_id: u64,
    pub short_id: u64,
    /// 主播 uid
    pub uid: u64,
    pub uname: String,
    pub title: String,
    /// 小分区
    pub area: String,
    /// 小分区 ID（开播时要传给 startLive）
    pub area_id: u64,
    /// 大分区
    pub parent_area: String,
    /// 大分区 ID
    pub parent_area_id: u64,
    /// 0 未开播 / 1 直播中 / 2 轮播
    pub live_status: i64,
    /// 人气值（热度，不是在线人数）
    pub popularity: u64,
    /// 粉丝数
    pub attention: u64,
    pub cover: String,
    pub keyframe: String,
    pub live_time: String,
    pub description: String,
}

impl RoomInfo {
    pub fn is_live(&self) -> bool {
        self.live_status == 1
    }

    pub fn status_text(&self) -> &'static str {
        match self.live_status {
            1 => "直播中",
            2 => "轮播中",
            _ => "未开播",
        }
    }
}

/// 弹幕服务器连接信息。
#[derive(Debug, Clone, Default)]
pub struct DanmuInfo {
    pub token: String,
    pub hosts: Vec<String>,
}

/// 弹幕服务器默认 host（拿不到 token 时兜底）。
pub const DEFAULT_DANMU_HOST: &str = "broadcastlv.chat.bilibili.com";

/// 把短号 / 真实号统一成真实房间号。
pub async fn resolve_room_id(http: &HttpClient, rid: u64) -> Result<u64> {
    let url = format!("https://api.live.bilibili.com/room/v1/Room/room_init?id={rid}");
    match http.api(&url).await {
        Ok(value) => {
            let room_id = value
                .get("data")
                .and_then(|d| d.get("room_id"))
                .and_then(Value::as_u64)
                .unwrap_or(rid);
            Ok(if room_id == 0 { rid } else { room_id })
        }
        Err(err) => {
            tracing::debug!(%err, rid, "room_init 失败，按原样使用房间号");
            Ok(rid)
        }
    }
}

/// 拉取直播间信息：优先 getRoomBaseInfo（字段全，含粉丝数/分区），失败退回 get_info。
pub async fn fetch_room_info(http: &HttpClient, rid: u64) -> Result<RoomInfo> {
    let room_id = resolve_room_id(http, rid).await?;
    let base_url = format!(
        "https://api.live.bilibili.com/xlive/web-room/v1/index/getRoomBaseInfo?req_biz=web_room_componet&room_ids={room_id}&from=0"
    );
    if let Ok(value) = http.api(&base_url).await
        && let Some(info) = parse_room_base(&value, room_id)
    {
        return Ok(info);
    }
    fetch_room_info_legacy(http, room_id).await
}

fn parse_room_base(value: &Value, fallback_id: u64) -> Option<RoomInfo> {
    let by_id = value.get("data")?.get("by_room_ids")?.as_object()?;
    let entry = by_id
        .get(&fallback_id.to_string())
        .or_else(|| by_id.values().next())?;
    Some(RoomInfo {
        room_id: entry
            .get("room_id")
            .and_then(Value::as_u64)
            .unwrap_or(fallback_id),
        short_id: entry.get("short_id").and_then(Value::as_u64).unwrap_or(0),
        uid: entry.get("uid").and_then(Value::as_u64).unwrap_or(0),
        uname: string_field(entry, "uname"),
        title: string_field(entry, "title"),
        area: string_field(entry, "area_name"),
        area_id: entry.get("area_id").and_then(Value::as_u64).unwrap_or(0),
        parent_area: string_field(entry, "parent_area_name"),
        parent_area_id: entry
            .get("parent_area_id")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        live_status: entry
            .get("live_status")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        popularity: entry.get("online").and_then(Value::as_u64).unwrap_or(0),
        attention: entry.get("attention").and_then(Value::as_u64).unwrap_or(0),
        cover: string_field(entry, "cover"),
        keyframe: string_field(entry, "keyframe"),
        live_time: string_field(entry, "live_time"),
        description: string_field(entry, "description"),
    })
}

async fn fetch_room_info_legacy(http: &HttpClient, room_id: u64) -> Result<RoomInfo> {
    let url = format!("https://api.live.bilibili.com/room/v1/Room/get_info?room_id={room_id}");
    let value = http.api(&url).await?;
    let data = value
        .get("data")
        .ok_or_else(|| Error::other("get_info 返回缺少 data"))?;
    Ok(RoomInfo {
        room_id: data
            .get("room_id")
            .and_then(Value::as_u64)
            .unwrap_or(room_id),
        short_id: data.get("short_id").and_then(Value::as_u64).unwrap_or(0),
        uid: data.get("uid").and_then(Value::as_u64).unwrap_or(0),
        uname: String::new(),
        title: string_field(data, "title"),
        area: string_field(data, "area_name"),
        area_id: data.get("area_id").and_then(Value::as_u64).unwrap_or(0),
        parent_area: string_field(data, "parent_area_name"),
        parent_area_id: data
            .get("parent_area_id")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        live_status: data.get("live_status").and_then(Value::as_i64).unwrap_or(0),
        popularity: data.get("online").and_then(Value::as_u64).unwrap_or(0),
        attention: data.get("attention").and_then(Value::as_u64).unwrap_or(0),
        cover: string_field(data, "user_cover"),
        keyframe: string_field(data, "keyframe"),
        live_time: string_field(data, "live_time"),
        description: string_field(data, "description"),
    })
}

/// 观众榜里的粉丝勋章。颜色由 B 站下发，前端直接用于渐变底色。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct AudienceMedal {
    pub name: String,
    pub level: u32,
    pub guard_level: u8,
    pub color_start: u64,
    pub color_end: u64,
    pub color_border: u64,
    pub is_light: bool,
}

/// 在线观众榜上的一位观众（官方「在线榜」）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct AudienceMember {
    pub rank: u32,
    pub uid: u64,
    pub name: String,
    pub face: String,
    pub score: u64,
    pub guard_level: u8,
    pub wealth_level: u32,
    pub medal: Option<AudienceMedal>,
}

impl AudienceMember {
    /// 从一条普通弹幕/进房/礼物事件里的用户生成观众条目。
    ///
    /// 官方在线榜在没有贡献值时不会返回任何人，这时本地最近见过的观众
    /// 至少能让面板有内容；贡献值保持 0，等官方榜单补齐后再覆盖。
    pub fn from_user(user: &User) -> Option<Self> {
        if user.uid == 0 || user.name.trim().is_empty() {
            return None;
        }
        Some(Self {
            rank: 0,
            uid: user.uid,
            name: user.name.clone(),
            face: user.face.clone(),
            score: 0,
            guard_level: user.guard.level(),
            wealth_level: 0,
            medal: user.medal.as_ref().map(|medal| AudienceMedal {
                name: medal.name.clone(),
                level: medal.level,
                guard_level: medal.guard.level(),
                color_start: parse_css_color(&medal.start),
                color_end: parse_css_color(&medal.end),
                color_border: parse_css_color(&medal.border),
                is_light: medal.light,
            }),
        })
    }
}

/// 把 `#RRGGBB` / `#RRGGBBAA` 解析成 B 站接口使用的 0xRRGGBB 整数。
fn parse_css_color(value: &str) -> u64 {
    let hex = value.trim().trim_start_matches('#');
    if hex.len() < 6 {
        return 0;
    }
    u64::from_str_radix(&hex[..6], 16).unwrap_or(0)
}

/// 当前直播间观众榜：在线人数 + 上榜观众 + 官方提示文案。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct AudienceInfo {
    pub online: Option<u64>,
    pub online_text: String,
    pub members: Vec<AudienceMember>,
    pub tips: String,
    pub value_text: String,
}

/// 当前在线人数（官方高能榜的 onlineNum）与官方缩写文本。
pub async fn fetch_online(
    http: &HttpClient,
    room_id: u64,
    anchor_uid: u64,
) -> Result<(Option<u64>, String)> {
    let url = format!(
        "https://api.live.bilibili.com/xlive/general-interface/v1/rank/getOnlineGoldRank?roomId={room_id}&ruid={anchor_uid}&page=1&pageSize=1"
    );
    let value = http.api(&url).await?;
    let data = value.get("data").unwrap_or(&Value::Null);
    let count = data
        .get("onlineNum")
        .and_then(Value::as_u64)
        .or_else(|| {
            data.get("onlineNumText")
                .and_then(Value::as_str)
                .and_then(crate::model::parse_short_count)
        })
        // 0 视为「没取到」，免得面板上出现「在线 0」
        .filter(|value| *value > 0);
    let text = data
        .get("onlineNumText")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok((count, text))
}

/// 拉取官方「房间观众」在线榜。
///
/// B 站官方直播间首屏调用的是 queryContributionRank，而不是高能榜：
/// - `switch=contribution_rank` 返回在线观众里按贡献值排序的榜单和在线人数；
/// - `switch=entry_time_rank` 返回按进房时间排序的观众，包含贡献值为 0 的
///   普通观众，正好补上「房间观众有几个人但榜是空的」的情况。
///
/// 两个结果合并后，既保留贡献值，也能展示没有投喂过的在线观众。
pub async fn fetch_audience(
    http: &HttpClient,
    room_id: u64,
    anchor_uid: u64,
    page_size: u32,
) -> Result<AudienceInfo> {
    let page_size = page_size.clamp(1, 100);
    let mut info = match fetch_online_rank(http, room_id, anchor_uid, page_size).await {
        Ok(info) => info,
        Err(err) => {
            tracing::warn!(%err, room_id, "queryContributionRank 失败，尝试高能榜");
            AudienceInfo::default()
        }
    };

    // 高能榜仍然是最可靠的在线人数来源；在线榜接口偶尔只给列表不给 count。
    if info.members.is_empty() || info.online.is_none() {
        let url = format!(
            "https://api.live.bilibili.com/xlive/general-interface/v1/rank/getOnlineGoldRank?roomId={room_id}&ruid={anchor_uid}&page=1&pageSize={page_size}"
        );
        if let Ok(value) = http.api(&url).await {
            merge_audience_info(&mut info, parse_audience(&value));
        }
    }

    // 高能榜在没有贡献值时是空的；getInfoByRoom 里还有一份在线榜快照，
    // 能拿到真正在线但还没投喂的观众。
    if info.members.is_empty()
        && let Ok(members) = fetch_room_rank_members(http, room_id).await
        && !members.is_empty()
    {
        merge_audience_members(&mut info.members, members);
    }

    if info.online.is_none() && !info.members.is_empty() {
        info.online = Some(info.members.len() as u64);
    }
    if info.online.is_none() {
        info.online_text.clear();
    } else if info.online_text.trim().is_empty()
        && let Some(online) = info.online
    {
        info.online_text = crate::model::format_count(online);
    }
    Ok(info)
}

const DEFAULT_AUDIENCE_TIPS: &str = "投喂、点赞、发弹幕均可上榜";
const DEFAULT_AUDIENCE_VALUE: &str = "贡献值";

/// 请求 queryContributionRank。`switch` 取 `contribution_rank` 或 `entry_time_rank`。
async fn query_contribution_rank(
    http: &HttpClient,
    room_id: u64,
    anchor_uid: u64,
    switch: &str,
    page_size: u32,
) -> Result<Value> {
    let url = format!(
        "https://api.live.bilibili.com/xlive/general-interface/v1/rank/queryContributionRank?ruid={anchor_uid}&room_id={room_id}&page=1&page_size={page_size}&type=online_rank&switch={switch}&platform=web"
    );
    http.api(&url).await
}

/// 官方「在线榜」的 REST 快照：贡献值榜 + 进房时间榜。
async fn fetch_online_rank(
    http: &HttpClient,
    room_id: u64,
    anchor_uid: u64,
    page_size: u32,
) -> Result<AudienceInfo> {
    let mut info = AudienceInfo::default();
    let mut last_error = None;
    match query_contribution_rank(http, room_id, anchor_uid, "contribution_rank", page_size).await {
        Ok(value) => info = parse_contribution_rank(&value),
        Err(err) => last_error = Some(err),
    }
    match query_contribution_rank(http, room_id, anchor_uid, "entry_time_rank", page_size).await {
        Ok(value) => merge_audience_info(&mut info, parse_contribution_rank(&value)),
        Err(err) => {
            if last_error.is_none() {
                last_error = Some(err);
            }
        }
    }
    if info.members.is_empty()
        && info.online.is_none()
        && let Some(err) = last_error
    {
        return Err(err);
    }
    Ok(info)
}

fn parse_contribution_rank(value: &Value) -> AudienceInfo {
    let data = value.get("data").unwrap_or(&Value::Null);
    let online = data
        .get("count")
        .and_then(value_as_u64)
        .filter(|value| *value > 0);
    let mut online_text = if online.is_some() {
        string_field(data, "count_text")
    } else {
        String::new()
    };
    if online_text.trim().is_empty()
        && let Some(online) = online
    {
        online_text = crate::model::format_count(online);
    }
    let members = data
        .get("item")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_audience_member).collect())
        .unwrap_or_default();
    let tips = data
        .get("tips_text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .unwrap_or(DEFAULT_AUDIENCE_TIPS)
        .to_string();
    let value_text = data
        .get("config")
        .and_then(|config| config.get("value_text"))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .unwrap_or(DEFAULT_AUDIENCE_VALUE)
        .to_string();
    AudienceInfo {
        online,
        online_text,
        members,
        tips,
        value_text,
    }
}

/// 把另一份观众数据并进当前结果；已有信息优先，缺失的字段才补。
fn merge_audience_info(base: &mut AudienceInfo, incoming: AudienceInfo) {
    if base.online.is_none() {
        base.online = incoming.online;
    }
    if base.online_text.trim().is_empty() {
        base.online_text = incoming.online_text;
    }
    if base.tips.trim().is_empty() {
        base.tips = incoming.tips;
    }
    if base.value_text.trim().is_empty() {
        base.value_text = incoming.value_text;
    }
    merge_audience_members(&mut base.members, incoming.members);
}

fn merge_audience_members(base: &mut Vec<AudienceMember>, incoming: Vec<AudienceMember>) {
    let mut members: HashMap<u64, AudienceMember> =
        base.drain(..).map(|member| (member.uid, member)).collect();
    for member in incoming {
        match members.entry(member.uid) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(member);
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                merge_rank_member(entry.get_mut(), member);
            }
        }
    }
    *base = members.into_values().collect();
    base.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then(left.rank.cmp(&right.rank))
            .then(left.name.cmp(&right.name))
    });
}

/// 从 getInfoByRoom 的在线榜快照里取观众。
///
/// 这是官方直播间首屏用的数据源：`online_gold_rank_info_v2.list` 是完整的
/// 在线榜，`room_rank_info...item` 是贡献榜兜底。两者都可能为空。
async fn fetch_room_rank_members(http: &HttpClient, room_id: u64) -> Result<Vec<AudienceMember>> {
    let url = format!(
        "https://api.live.bilibili.com/xlive/web-room/v1/index/getInfoByRoom?room_id={room_id}"
    );
    let value = http.api(&url).await?;
    Ok(parse_room_rank_members(&value))
}

fn parse_room_rank_members(value: &Value) -> Vec<AudienceMember> {
    let data = value.get("data").unwrap_or(&Value::Null);
    let mut members: HashMap<u64, AudienceMember> = HashMap::new();
    let sources = [
        data.get("online_gold_rank_info_v2")
            .and_then(|info| info.get("list"))
            .and_then(Value::as_array),
        data.get("room_rank_info")
            .and_then(|info| info.get("user_rank_entry"))
            .and_then(|entry| entry.get("user_contribution_rank_entry"))
            .and_then(|entry| entry.get("item"))
            .and_then(Value::as_array),
    ];
    for items in sources.into_iter().flatten() {
        for item in items {
            let Some(member) = parse_audience_member(item) else {
                continue;
            };
            match members.entry(member.uid) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(member);
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    merge_rank_member(entry.get_mut(), member);
                }
            }
        }
    }
    let mut members: Vec<_> = members.into_values().collect();
    members.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then(left.rank.cmp(&right.rank))
    });
    members
}

/// 同一个 uid 在在线榜和贡献榜里的信息互补：合并分数、粉丝牌等。
fn merge_rank_member(base: &mut AudienceMember, incoming: AudienceMember) {
    if base.name.trim().is_empty() {
        base.name = incoming.name;
    }
    if base.face.trim().is_empty() {
        base.face = incoming.face;
    }
    base.score = base.score.max(incoming.score);
    base.guard_level = base.guard_level.max(incoming.guard_level);
    base.wealth_level = base.wealth_level.max(incoming.wealth_level);
    if base.medal.is_none() {
        base.medal = incoming.medal;
    }
    // 贡献榜和进房时间榜的 rank 含义不同，不能拿较小值互相覆盖；
    // 当前来源没给名次时才用另一份补齐。
    if base.rank == 0 {
        base.rank = incoming.rank;
    }
}

fn parse_audience(value: &Value) -> AudienceInfo {
    let data = value.get("data").unwrap_or(&Value::Null);
    let online = data
        .get("onlineNum")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0);
    let online_text = data
        .get("onlineNumText")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let members = data
        .get("OnlineRankItem")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_audience_member).collect())
        .unwrap_or_default();
    let tips = data
        .get("tips_text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .unwrap_or("投喂、发弹幕均可上榜")
        .to_string();
    let value_text = data
        .get("value_text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .unwrap_or("贡献值")
        .to_string();
    AudienceInfo {
        online,
        online_text,
        members,
        tips,
        value_text,
    }
}

pub(crate) fn parse_audience_member(item: &Value) -> Option<AudienceMember> {
    let uinfo = item.get("uinfo").filter(|value| !value.is_null());
    let base = uinfo.and_then(|value| value.get("base"));
    let name = string_field(item, "name")
        .or_else_non_empty(|| string_field(item, "uname"))
        .or_else_non_empty(|| {
            base.map(|value| string_field(value, "name"))
                .unwrap_or_default()
        });
    if name.is_empty() {
        return None;
    }
    let face = string_field(item, "face").or_else_non_empty(|| {
        base.map(|value| string_field(value, "face"))
            .unwrap_or_default()
    });
    let medal = item
        .get("medalInfo")
        .or_else(|| item.get("medal_info"))
        .or_else(|| uinfo.and_then(|value| value.get("medal")))
        .filter(|medal| !medal.is_null())
        .and_then(parse_audience_medal);
    let uid = item
        .get("uid")
        .and_then(value_as_u64)
        .or_else(|| {
            uinfo
                .and_then(|value| value.get("uid"))
                .and_then(value_as_u64)
        })
        .unwrap_or_default();
    Some(AudienceMember {
        rank: item
            .get("userRank")
            .or_else(|| item.get("rank"))
            .and_then(value_as_u64)
            .unwrap_or_default() as u32,
        uid,
        name,
        face,
        score: item.get("score").and_then(value_as_u64).unwrap_or_default(),
        guard_level: item
            .get("guard_level")
            .and_then(value_as_u64)
            .filter(|level| *level > 0)
            .or_else(|| {
                uinfo
                    .and_then(|value| value.get("guard"))
                    .and_then(|guard| guard.get("level"))
                    .and_then(value_as_u64)
            })
            .unwrap_or_default() as u8,
        wealth_level: item
            .get("wealth_level")
            .and_then(value_as_u64)
            .filter(|level| *level > 0)
            .or_else(|| {
                uinfo
                    .and_then(|value| value.get("wealth"))
                    .and_then(|wealth| wealth.get("level"))
                    .and_then(value_as_u64)
            })
            .unwrap_or_default() as u32,
        medal,
    })
}

fn parse_audience_medal(medal: &Value) -> Option<AudienceMedal> {
    let name = string_field(medal, "medalName")
        .or_else_non_empty(|| string_field(medal, "medal_name"))
        .or_else_non_empty(|| string_field(medal, "name"));
    if name.is_empty() {
        return None;
    }
    Some(AudienceMedal {
        name,
        level: medal
            .get("level")
            .and_then(value_as_u64)
            .unwrap_or_default() as u32,
        guard_level: medal
            .get("guardLevel")
            .or_else(|| medal.get("guard_level"))
            .and_then(value_as_u64)
            .unwrap_or_default() as u8,
        color_start: medal
            .get("medalColorStart")
            .or_else(|| medal.get("medal_color_start"))
            .or_else(|| medal.get("color_start"))
            .and_then(value_as_u64)
            .unwrap_or_default(),
        color_end: medal
            .get("medalColorEnd")
            .or_else(|| medal.get("medal_color_end"))
            .or_else(|| medal.get("color_end"))
            .and_then(value_as_u64)
            .unwrap_or_default(),
        color_border: medal
            .get("medalColorBorder")
            .or_else(|| medal.get("medal_color_border"))
            .or_else(|| medal.get("color_border"))
            .and_then(value_as_u64)
            .unwrap_or_default(),
        is_light: medal
            .get("isLight")
            .or_else(|| medal.get("is_light"))
            .and_then(value_as_bool)
            .unwrap_or(false),
    })
}

fn value_as_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .or_else(|| value.as_f64().map(|number| number.max(0.0) as u64))
}

fn value_as_bool(value: &Value) -> Option<bool> {
    value
        .as_bool()
        .or_else(|| value_as_u64(value).map(|number| number != 0))
}

/// 一个只在字符串为空时尝试另一个来源的小工具。
trait OrElseNonEmpty {
    fn or_else_non_empty(self, other: impl FnOnce() -> String) -> String;
}

impl OrElseNonEmpty for String {
    fn or_else_non_empty(self, other: impl FnOnce() -> String) -> String {
        if self.trim().is_empty() {
            other()
        } else {
            self
        }
    }
}

/// getDanmuInfo 需要 WBI 签名；失败时退回默认 host + 空 token（仍然能收到公开弹幕）。
pub async fn fetch_danmu_info(http: &HttpClient, room_id: u64) -> Result<DanmuInfo> {
    let unsigned = format!(
        "https://api.live.bilibili.com/xlive/web-room/v1/index/getDanmuInfo?id={room_id}&type=0"
    );
    let signed = match http.wbi_sign(&unsigned).await {
        Ok(signed) => signed,
        Err(err) => {
            tracing::warn!(%err, room_id, "WBI 签名失败，尝试未签名请求");
            unsigned
        }
    };

    match http.api(&signed).await {
        Ok(value) => {
            let data = value.get("data").cloned().unwrap_or(Value::Null);
            let token = data
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let hosts: Vec<String> = data
                .get("host_list")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|h| h.get("host").and_then(Value::as_str))
                        .filter(|host| !host.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if hosts.is_empty() {
                return Ok(DanmuInfo {
                    token,
                    hosts: vec![DEFAULT_DANMU_HOST.to_string()],
                });
            }
            Ok(DanmuInfo { token, hosts })
        }
        Err(err) => {
            tracing::warn!(%err, room_id, "getDanmuInfo 失败，使用默认弹幕服务器");
            Ok(DanmuInfo {
                token: String::new(),
                hosts: vec![DEFAULT_DANMU_HOST.to_string()],
            })
        }
    }
}

fn string_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_INFO: &str = r#"{
        "code": 0,
        "data": {
            "by_room_ids": {
                "7734200": {
                    "room_id": 7734200, "short_id": 6, "uid": 50329118,
                    "title": "【直播】TES vs G2", "area_name": "游戏赛事",
                    "area_id": 86, "parent_area_id": 1,
                    "parent_area_name": "赛事", "live_status": 1,
                    "online": 144530136, "attention": 17099844,
                    "uname": "哔哩哔哩英雄联盟赛事",
                    "cover": "https://i0.hdslb.com/bfs/live/a.jpg",
                    "live_time": "2026-10-15 15:50:15"
                }
            }
        }
    }"#;

    #[test]
    fn parses_room_base_info() {
        let value: Value = serde_json::from_str(BASE_INFO).unwrap();
        let info = parse_room_base(&value, 7734200).unwrap();
        assert_eq!(info.room_id, 7734200);
        assert_eq!(info.uname, "哔哩哔哩英雄联盟赛事");
        assert_eq!(info.area, "游戏赛事");
        assert_eq!(info.area_id, 86);
        assert_eq!(info.parent_area_id, 1);
        assert!(info.is_live());
        assert_eq!(info.popularity, 144_530_136);
        assert_eq!(info.attention, 17_099_844);
    }

    const AUDIENCE: &str = r#"{
        "code": 0,
        "data": {
            "onlineNum": 3,
            "onlineNumText": "3",
            "tips_text": "投喂、发弹幕均可上榜",
            "value_text": "贡献值",
            "OnlineRankItem": [
                {
                    "userRank": 1, "uid": 1001, "name": "YoiHan",
                    "face": "https://i0.hdslb.com/bfs/face/a.jpg",
                    "score": 128000, "guard_level": 3, "wealth_level": 42,
                    "medalInfo": {
                        "guardLevel": 3, "medalName": "lumtv", "level": 15,
                        "medalColorStart": 12478086, "medalColorEnd": 16744192,
                        "medalColorBorder": 16744192, "isLight": true
                    }
                },
                { "userRank": 2, "uid": 1002, "name": "路人", "face": "", "score": 0 }
            ]
        }
    }"#;

    const ROOM_RANK: &str = r#"{
        "code": 0,
        "data": {
            "online_gold_rank_info_v2": {
                "list": [
                    {
                        "uid": 1001, "uname": "YoiHan", "face": "https://i0.hdslb.com/bfs/face/a.jpg",
                        "score": "0", "rank": 1, "guard_level": 0, "wealth_level": 0,
                        "uinfo": {
                            "uid": 1001,
                            "base": { "name": "YoiHan", "face": "https://i0.hdslb.com/bfs/face/a.jpg", "is_mystery": false },
                            "medal": { "name": "lumtv", "level": 15, "color_start": 12478086, "color_end": 16744192, "color_border": 16744192, "is_light": 1, "guard_level": 3 },
                            "wealth": { "level": 5 }
                        }
                    }
                ]
            },
            "room_rank_info": {
                "user_rank_entry": {
                    "user_contribution_rank_entry": {
                        "item": [
                            { "uid": 1001, "name": "YoiHan", "face": "", "score": 128000, "userRank": 2 },
                            { "uid": 1002, "name": "路人", "face": "", "score": 0, "rank": 3 }
                        ]
                    }
                }
            }
        }
    }"#;

    #[test]
    fn parses_room_rank_snapshot() {
        let value: Value = serde_json::from_str(ROOM_RANK).unwrap();
        let members = parse_room_rank_members(&value);
        assert_eq!(members.len(), 2);
        assert_eq!(members[0].uid, 1001);
        assert_eq!(members[0].score, 128_000);
        assert_eq!(members[0].wealth_level, 5);
        let medal = members[0].medal.as_ref().unwrap();
        assert_eq!(medal.name, "lumtv");
        assert_eq!(medal.level, 15);
        assert!(medal.is_light);
        assert_eq!(members[1].name, "路人");
        assert_eq!(members[1].rank, 3);
    }

    #[test]
    fn parses_audience_rank() {
        let value: Value = serde_json::from_str(AUDIENCE).unwrap();
        let audience = parse_audience(&value);
        assert_eq!(audience.online, Some(3));
        assert_eq!(audience.online_text, "3");
        assert_eq!(audience.tips, "投喂、发弹幕均可上榜");
        assert_eq!(audience.value_text, "贡献值");
        assert_eq!(audience.members.len(), 2);
        assert_eq!(audience.members[0].name, "YoiHan");
        assert_eq!(audience.members[0].score, 128_000);
        let medal = audience.members[0].medal.as_ref().unwrap();
        assert_eq!(medal.name, "lumtv");
        assert_eq!(medal.level, 15);
        assert_eq!(medal.guard_level, 3);
        assert_eq!(medal.color_start, 12_478_086);
        assert!(medal.is_light);
        assert!(audience.members[1].medal.is_none());
    }

    #[test]
    fn audience_survives_json_roundtrip() {
        let value: Value = serde_json::from_str(AUDIENCE).unwrap();
        let audience = parse_audience(&value);
        let text = serde_json::to_string(&audience).unwrap();
        let back: AudienceInfo = serde_json::from_str(&text).unwrap();
        assert_eq!(back, audience);
    }

    #[test]
    fn parsed_info_survives_json_roundtrip() {
        let value: Value = serde_json::from_str(BASE_INFO).unwrap();
        let info = parse_room_base(&value, 7734200).unwrap();
        let text = serde_json::to_string(&info).unwrap();
        let back: RoomInfo = serde_json::from_str(&text).unwrap();
        assert_eq!(back, info);
    }

    const CONTRIBUTION_RANK: &str = r#"{
        "code": 0,
        "data": {
            "count": 2,
            "count_text": "2",
            "tips_text": "",
            "config": { "value_text": "贡献值" },
            "item": [
                {
                    "rank": 1, "uid": 2001, "name": "投喂观众", "face": "https://i0.hdslb.com/bfs/face/b.jpg",
                    "score": 50, "guard_level": 2, "wealth_level": 8,
                    "medal_info": {
                        "medal_name": "测试牌", "level": 9, "guard_level": 2,
                        "medal_color_start": 11184810, "medal_color_end": 16777215,
                        "medal_color_border": 11184810, "is_light": 1
                    }
                },
                { "rank": 2, "uid": 2002, "name": "零贡献观众", "face": "", "score": 0 }
            ]
        }
    }"#;

    const ENTRY_TIME_RANK: &str = r#"{
        "code": 0,
        "data": {
            "count": 0,
            "count_text": "",
            "item": [
                { "rank": 1, "uid": 2002, "name": "零贡献观众", "face": "", "score": 0 },
                { "rank": 2, "uid": 2003, "name": "刚进房观众", "face": "", "score": 0 }
            ]
        }
    }"#;

    #[test]
    fn merges_contribution_and_entry_time_rank() {
        let contribution: Value = serde_json::from_str(CONTRIBUTION_RANK).unwrap();
        let entry: Value = serde_json::from_str(ENTRY_TIME_RANK).unwrap();
        let mut audience = parse_contribution_rank(&contribution);
        assert_eq!(audience.online, Some(2));
        assert_eq!(audience.online_text, "2");
        assert_eq!(audience.tips, "投喂、点赞、发弹幕均可上榜");
        assert_eq!(audience.value_text, "贡献值");
        assert_eq!(audience.members.len(), 2);

        merge_audience_info(&mut audience, parse_contribution_rank(&entry));
        assert_eq!(audience.online, Some(2));
        assert_eq!(audience.members.len(), 3);
        assert_eq!(audience.members[0].name, "投喂观众");
        assert_eq!(audience.members[0].score, 50);
        let medal = audience.members[0].medal.as_ref().unwrap();
        assert_eq!(medal.name, "测试牌");
        assert_eq!(medal.level, 9);
        assert_eq!(medal.color_start, 11_184_810);
        assert!(medal.is_light);
        assert!(audience.members.iter().any(|member| member.uid == 2003));
        // 同一个 uid 在两份榜里出现时只保留一条，贡献值不会被 0 覆盖。
        let zero = audience
            .members
            .iter()
            .find(|member| member.uid == 2002)
            .unwrap();
        assert_eq!(zero.score, 0);
        assert_eq!(
            audience
                .members
                .iter()
                .filter(|member| member.uid == 2002)
                .count(),
            1
        );
    }
}
