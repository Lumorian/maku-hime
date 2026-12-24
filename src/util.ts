import type { ChatEmoticon, Event, GuardLevel, RoomState } from "./types";

/** 按 B 站习惯缩写数字：9999 / 1.2万 / 13万 / 1.2亿 */
export function formatCount(value: number | null | undefined): string {
  const number = Math.max(0, Math.floor(value ?? 0));
  if (number < 10_000) return String(number);
  // 按 B 站习惯向下截断到一位小数：999999 → 99.9万（四舍五入会变成 100万）
  const unit = number >= 100_000_000 ? 100_000_000 : 10_000;
  const scaled = Math.floor((number / unit) * 10) / 10;
  return `${trimZero(scaled.toFixed(1))}${unit === 100_000_000 ? "亿" : "万"}`;
}

function trimZero(text: string): string {
  return text.endsWith(".0") ? text.slice(0, -2) : text;
}

/** 在线人数文案：优先官方缩写，其次本地缩写，最后退回人气。 */
export function onlineLabel(room: RoomState): string {
  if (!room) return "";
  if (room.online_text) return `在线 ${room.online_text}`;
  if (room.online != null) return `在线 ${formatCount(room.online)}`;
  if (room.popularity) return `人气 ${formatCount(room.popularity)}`;
  return room.live_status === 1 ? "直播中" : "";
}

export function liveBadge(room: RoomState): { dot: string; text: string } {
  if (room.live_status === 1) {
    return { dot: "live", text: "直播中" };
  }
  if (room.live_status === 2) {
    return { dot: "replay", text: "轮播中" };
  }
  return { dot: "offline", text: "未开播" };
}

export function timeAgo(ts: number | null | undefined): string {
  if (!ts) return "—";
  const diff = Math.max(0, Date.now() - ts) / 1000;
  if (diff < 10) return "刚刚";
  if (diff < 60) return `${Math.floor(diff)} 秒前`;
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86_400) return `${Math.floor(diff / 3600)} 小时前`;
  const date = new Date(ts);
  return `${date.getMonth() + 1}-${date.getDate()} ${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;
}

export function clockOf(ts: number): string {
  const date = new Date(ts);
  return `${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;
}

export const GUARD_LABEL: Record<GuardLevel, string> = {
  none: "",
  governor: "总督",
  admiral: "提督",
  captain: "舰长",
};

export function guardClass(level: GuardLevel): string {
  return level === "none" ? "" : `guard-${level}`;
}

/** 腾讯/哔哩哩风格的价格格式：30 → 30，128.5 → 128.5 */
export function formatPrice(price: number): string {
  if (!Number.isFinite(price)) return "0";
  return price % 1 === 0 ? String(price) : price.toFixed(2);
}

/** 弹幕正文切成「文字 / 内联表情」片段，供弹幕墙渲染。 */
export type ChatSegment =
  | { kind: "text"; value: string }
  | { kind: "emote"; emote: ChatEmoticon };

/**
 * 把正文按表情标记切开。
 *
 * `[滑稽]` 这类标记在正文里是普通字符，B 站另外给一张对照表（`emots`），
 * 客户端自己替换成图。但对照表只覆盖 B 站服务端展开过的表情：装扮包、IP 联动包、
 * 部分较新的小黄脸它都不展开（`[doge_金箍]`、`[tv_坏笑]`…），这时候
 * 直播间里只剩一串文字。`catalog` 是本客户端自己从表情面板建的目录，
 * 只放直播间会展开的经典小黄脸（见 `emotes.ts`），用来补上对照表里缺的那部分。
 *
 * 只认完整的 `[表情]` 标记：B 站的表情文本一定带方括号，不能把普通正文里的
 * 单字（比如「你好啊」里的「啊」）当成表情。匹配时长的标记优先，避免
 * `[doge]` 把 `[doge_金箍]` 的前缀吃掉。
 */
const EMOTE_ONLY = /^\[[^[\]]{1,30}\]$/;

export function splitChatText(
  text: string,
  emots: ChatEmoticon[] | null | undefined,
  catalog?: Record<string, ChatEmoticon> | null,
): ChatSegment[] {
  const byText = new Map<string, ChatEmoticon>();
  for (const emote of emots ?? []) {
    if (!emote?.text || byText.has(emote.text)) continue;
    if (!EMOTE_ONLY.test(emote.text)) continue;
    if (!emoteImageUrl(emote.url)) continue;
    byText.set(emote.text, emote);
  }
  for (const [key, emote] of Object.entries(catalog ?? {})) {
    if (byText.has(key)) continue;
    if (!EMOTE_ONLY.test(key)) continue;
    if (!emoteImageUrl(emote.url)) continue;
    byText.set(key, emote);
  }
  const usable = [...byText.values()].sort(
    (left, right) => right.text.length - left.text.length,
  );
  if (!text) return [];
  if (usable.length === 0) return [{ kind: "text", value: text }];

  const segments: ChatSegment[] = [];
  let buffer = "";
  let index = 0;
  while (index < text.length) {
    const hit = usable.find((emote) => text.startsWith(emote.text, index));
    if (hit) {
      if (buffer) {
        segments.push({ kind: "text", value: buffer });
        buffer = "";
      }
      segments.push({ kind: "emote", emote: hit });
      index += hit.text.length;
      continue;
    }
    buffer += text[index];
    index += 1;
  }
  if (buffer) segments.push({ kind: "text", value: buffer });
  return segments;
}

export function eventSummary(event: Event): string {
  switch (event.type) {
    case "chat":
      return event.text;
    case "gift":
      return `送出 ${event.gift.name} x${event.gift.num}`;
    case "guard":
      return `开通了 ${event.item}`;
    case "super_chat":
      return `醒目留言 ¥${formatPrice(event.price)}`;
    case "enter":
      return "进入直播间";
    case "like":
      return "点赞";
    default:
      return event.type;
  }
}

export function isSystemEvent(event: Event): boolean {
  return (
    event.type === "popularity" ||
    event.type === "watched" ||
    event.type === "online_rank" ||
    event.type === "live_status" ||
    event.type === "room_update"
  );
}

/** data: URI 里只接受常见的位图格式（SVG 可以内嵌脚本，直接排除）。 */
const SAFE_DATA_IMAGE = /^data:image\/(png|jpe?g|gif|webp|avif|bmp)[;,]/i;

/** 去掉控制字符与空白（`java\nscript:` 这类变形靠它们绕过前缀判断）。 */
function stripControlChars(raw: string): string {
  let out = "";
  for (const char of raw) {
    const code = char.codePointAt(0) ?? 0;
    if (code > 0x20 && code !== 0x7f) out += char;
  }
  return out;
}

/**
 * 过滤 `<img src>` 的地址。
 *
 * 头像、表情包、铭牌图标这些地址都来自 B 站接口，属于「远端可控的字符串」。
 * 直接塞进 src，至少能用 `data:` / `file:` 把用户浏览器的请求导向任意地址，
 * 所以这里只放行 http(s) 和常见位图的 data URI，其余一律当作没有图片。
 */
export function safeImageUrl(raw: string | null | undefined): string | undefined {
  if (!raw) return undefined;
  // 先去掉空白与控制字符：`java\nscript:` 这类变形绕不过去
  const cleaned = stripControlChars(raw);
  if (!cleaned) return undefined;
  if (cleaned.toLowerCase().startsWith("data:")) {
    return SAFE_DATA_IMAGE.test(cleaned) ? cleaned : undefined;
  }
  // 协议相对地址（//i0.hdslb.com/...）不能按本地源解析，否则会变成
  // http://127.0.0.1//i0.hdslb.com 这种 404；B 站图片一律走 https。
  const absolute = cleaned.startsWith("//") ? `https:${cleaned}` : cleaned;
  try {
    const url = new URL(absolute, window.location.origin);
    if (url.protocol === "http:" || url.protocol === "https:") return url.href;
  } catch {
    return undefined;
  }
  return undefined;
}

/** 一条弹幕里 `[表情]` 这种标记的形态（B 站的表情名不含方括号）。 */
const EMOTE_TOKEN = /\[[^[\]]{1,30}\]/g;

/**
 * B 站服务端单条弹幕的**原始字符**上限（实测：54 个字符通过，55 个字符起
 * `1003212 超出限制长度`）。表情虽然按 1 个字计数，原始字符却照样占位，
 * 所以一条弹幕能放几个表情是被这个上限卡住的（`[滑稽]` 占 4 个字符，最多十三个）。
 */
export const CHAT_RAW_MAX = 54;

/**
 * 弹幕的「显示长度」：B 站把每个 `[表情]` 记 1 个字，其他字符各记 1 个字。
 *
 * 官方输入框的 `n/20` 就是这个口径，所以 `[滑稽][滑稽][滑稽]` 是 3 个字而不是 18 个。
 */
export function chatLength(text: string): number {
  return text.replace(EMOTE_TOKEN, "x").length;
}

/**
 * 一次输入最多拆成这么多条弹幕（防止把一整本书粘进来刷屏）。
 * 与后端 `sender::CHAT_TOTAL_MAX` 保持一致。
 */
export const CHAT_TOTAL_MAX = 2000;

/** 整段输入的原始字符上限（表情标记也占字符）。 */
export const CHAT_TOTAL_RAW_MAX = 8000;

/** 整段输入是否在总上限内（单条上限由服务端分批处理）。 */
export function chatWithinTotal(text: string): boolean {
  const trimmed = text.trim();
  return chatLength(trimmed) <= CHAT_TOTAL_MAX && trimmed.length <= CHAT_TOTAL_RAW_MAX;
}

/**
 * 把长文本按「单条最多 maxUnits 个字 / rawMax 个字符」预演切成多条。
 *
 * 只用于输入框里提示「会分几条发」，真正发送时服务端还会按同一套规则再切一次。
 * 切分不会把 `[表情]` 标记拆成半截。
 */
export function planChatBatches(
  text: string,
  maxUnits: number,
  rawMax: number = CHAT_RAW_MAX,
): string[] {
  const trimmed = text.trim();
  if (!trimmed) return [];
  const limit = Math.max(1, maxUnits);
  const batches: string[] = [];
  let current = "";
  let units = 0;
  let raw = 0;
  let index = 0;
  while (index < trimmed.length) {
    EMOTE_TOKEN.lastIndex = index;
    const match = EMOTE_TOKEN.exec(trimmed);
    const isToken = match !== null && match.index === index;
    const value = isToken ? match[0] : trimmed[index];
    if (current && (units + 1 > limit || raw + value.length > rawMax)) {
      batches.push(current);
      current = "";
      units = 0;
      raw = 0;
    }
    current += value;
    units += 1;
    raw += value.length;
    index += value.length;
  }
  if (current) batches.push(current);
  return batches;
}

/**
 * 按上限截断，**不拆开表情标记**（否则会得到 `[doge_金箍][d` 这种半截文本）。
 *
 * 同时受「显示长度」和「原始字符」两个约束，跟 B 站的接受范围保持一致。
 */
export function clipChat(text: string, maxUnits: number, rawMax: number = CHAT_RAW_MAX): string {
  let out = "";
  let units = 0;
  let index = 0;
  while (index < text.length) {
    EMOTE_TOKEN.lastIndex = index;
    const match = EMOTE_TOKEN.exec(text);
    const value = match && match.index === index ? match[0] : text[index];
    const cost = match && match.index === index ? 1 : 1;
    if (units + cost > maxUnits || out.length + value.length > rawMax) break;
    out += value;
    units += cost;
    index += value.length;
  }
  return out;
}

/** 这条内容能不能发出去（显示长度与原始字符都过）。 */
export function chatFits(text: string, maxUnits: number, rawMax: number = CHAT_RAW_MAX): boolean {
  const trimmed = text.trim();
  return chatLength(trimmed) <= maxUnits && trimmed.length <= rawMax;
}

/** 表情图地址：只认「看起来是图片」的 http(s) 地址。 */
export function emoteImageUrl(raw: string | null | undefined): string | undefined {
  const src = safeImageUrl(raw);
  if (!src) return undefined;
  // 颜文字包的 url 字段其实是文字本身，safeImageUrl 会把它当相对路径拼成本地地址，
  // 直接塞进 src 就是一张碎图。这里按扩展名再筛一次。
  return /\.(png|jpe?g|gif|webp|avif|bmp)(?:[?#].*)?$/i.test(src) ? src : undefined;
}

export function cn(...values: Array<string | false | null | undefined>): string {
  return values.filter(Boolean).join(" ");
}
