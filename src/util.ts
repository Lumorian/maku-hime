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
  { kind: "text"; value: string } | { kind: "emote"; emote: ChatEmoticon };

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
export function safeImageUrl(
  raw: string | null | undefined,
): string | undefined {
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

/**
 * B 站服务端单条弹幕的显示宽度上限（实测 `dm_config.length = 80`）。
 *
 * 服务端不是按「字符数」算，也不是把 `[表情]` 整体算 1：
 * ASCII / 半角符号 1，汉字 / 全角 / emoji 2，`[滑稽]` 按字符累加 = 6。
 */
export const CHAT_MAX_LENGTH = 80;

/** Unicode 16 的 East Asian Width 为 W/F 的码点区间，与后端 `sender::WIDE_RANGES` 一致。 */
const WIDE_RANGES: ReadonlyArray<readonly [number, number]> = [
  [0x1100, 0x115f],
  [0x231a, 0x231b],
  [0x2329, 0x232a],
  [0x23e9, 0x23ec],
  [0x23f0, 0x23f0],
  [0x23f3, 0x23f3],
  [0x25fd, 0x25fe],
  [0x2614, 0x2615],
  [0x2630, 0x2637],
  [0x2648, 0x2653],
  [0x267f, 0x267f],
  [0x268a, 0x268f],
  [0x2693, 0x2693],
  [0x26a1, 0x26a1],
  [0x26aa, 0x26ab],
  [0x26bd, 0x26be],
  [0x26c4, 0x26c5],
  [0x26ce, 0x26ce],
  [0x26d4, 0x26d4],
  [0x26ea, 0x26ea],
  [0x26f2, 0x26f3],
  [0x26f5, 0x26f5],
  [0x26fa, 0x26fa],
  [0x26fd, 0x26fd],
  [0x2705, 0x2705],
  [0x270a, 0x270b],
  [0x2728, 0x2728],
  [0x274c, 0x274c],
  [0x274e, 0x274e],
  [0x2753, 0x2755],
  [0x2757, 0x2757],
  [0x2795, 0x2797],
  [0x27b0, 0x27b0],
  [0x27bf, 0x27bf],
  [0x2b1b, 0x2b1c],
  [0x2b50, 0x2b50],
  [0x2b55, 0x2b55],
  [0x2e80, 0x2e99],
  [0x2e9b, 0x2ef3],
  [0x2f00, 0x2fd5],
  [0x2ff0, 0x303e],
  [0x3041, 0x3096],
  [0x3099, 0x30ff],
  [0x3105, 0x312f],
  [0x3131, 0x318e],
  [0x3190, 0x31e5],
  [0x31ef, 0x321e],
  [0x3220, 0x3247],
  [0x3250, 0xa48c],
  [0xa490, 0xa4c6],
  [0xa960, 0xa97c],
  [0xac00, 0xd7a3],
  [0xf900, 0xfaff],
  [0xfe10, 0xfe19],
  [0xfe30, 0xfe52],
  [0xfe54, 0xfe66],
  [0xfe68, 0xfe6b],
  [0xff01, 0xff60],
  [0xffe0, 0xffe6],
  [0x16fe0, 0x16fe4],
  [0x16ff0, 0x16ff1],
  [0x17000, 0x187f7],
  [0x18800, 0x18cd5],
  [0x18cff, 0x18d08],
  [0x1aff0, 0x1aff3],
  [0x1aff5, 0x1affb],
  [0x1affd, 0x1affe],
  [0x1b000, 0x1b122],
  [0x1b132, 0x1b132],
  [0x1b150, 0x1b152],
  [0x1b155, 0x1b155],
  [0x1b164, 0x1b167],
  [0x1b170, 0x1b2fb],
  [0x1d300, 0x1d356],
  [0x1d360, 0x1d376],
  [0x1f004, 0x1f004],
  [0x1f0cf, 0x1f0cf],
  [0x1f18e, 0x1f18e],
  [0x1f191, 0x1f19a],
  [0x1f200, 0x1f202],
  [0x1f210, 0x1f23b],
  [0x1f240, 0x1f248],
  [0x1f250, 0x1f251],
  [0x1f260, 0x1f265],
  [0x1f300, 0x1f320],
  [0x1f32d, 0x1f335],
  [0x1f337, 0x1f37c],
  [0x1f37e, 0x1f393],
  [0x1f3a0, 0x1f3ca],
  [0x1f3cf, 0x1f3d3],
  [0x1f3e0, 0x1f3f0],
  [0x1f3f4, 0x1f3f4],
  [0x1f3f8, 0x1f43e],
  [0x1f440, 0x1f440],
  [0x1f442, 0x1f4fc],
  [0x1f4ff, 0x1f53d],
  [0x1f54b, 0x1f54e],
  [0x1f550, 0x1f567],
  [0x1f57a, 0x1f57a],
  [0x1f595, 0x1f596],
  [0x1f5a4, 0x1f5a4],
  [0x1f5fb, 0x1f64f],
  [0x1f680, 0x1f6c5],
  [0x1f6cc, 0x1f6cc],
  [0x1f6d0, 0x1f6d2],
  [0x1f6d5, 0x1f6d7],
  [0x1f6dc, 0x1f6df],
  [0x1f6eb, 0x1f6ec],
  [0x1f6f4, 0x1f6fc],
  [0x1f7e0, 0x1f7eb],
  [0x1f7f0, 0x1f7f0],
  [0x1f90c, 0x1f93a],
  [0x1f93c, 0x1f945],
  [0x1f947, 0x1f9ff],
  [0x1fa70, 0x1fa7c],
  [0x1fa80, 0x1fa89],
  [0x1fa8f, 0x1fac6],
  [0x1face, 0x1fadc],
  [0x1fadf, 0x1fae9],
  [0x1faf0, 0x1faf8],
  [0x20000, 0x2fffd],
  [0x30000, 0x3fffd],
];

function charWidth(codePoint: number): number {
  let low = 0;
  let high = WIDE_RANGES.length - 1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    const [start, end] = WIDE_RANGES[mid];
    if (codePoint < start) high = mid - 1;
    else if (codePoint > end) low = mid + 1;
    else return 2;
  }
  return 1;
}

/** Unicode White_Space 属性，与 Rust `char::is_whitespace` / `str::trim()` 对齐。 */
function isChatWhitespace(codePoint: number): boolean {
  return (
    (codePoint >= 0x09 && codePoint <= 0x0d) ||
    codePoint === 0x20 ||
    codePoint === 0x85 ||
    codePoint === 0xa0 ||
    codePoint === 0x1680 ||
    (codePoint >= 0x2000 && codePoint <= 0x200a) ||
    codePoint === 0x2028 ||
    codePoint === 0x2029 ||
    codePoint === 0x202f ||
    codePoint === 0x205f ||
    codePoint === 0x3000
  );
}

/**
 * 与 Rust `str::trim()` 对齐的空白裁剪。
 * JS 的 `String.prototype.trim()` 会裁掉 BOM（U+FEFF），却漏掉 U+0085，
 * 而 Rust 恰好相反；两端不一致会让「前端允许、后端拒绝」。
 */
export function trimChat(text: string): string {
  let start = 0;
  let end = text.length;
  while (start < end && isChatWhitespace(text.charCodeAt(start))) start += 1;
  while (end > start && isChatWhitespace(text.charCodeAt(end - 1))) end -= 1;
  return text.slice(start, end);
}

/** 弹幕的显示宽度：B 站服务端实际使用的长度口径。 */
export function chatLength(
  text: string,
  cap = Number.POSITIVE_INFINITY,
): number {
  let width = 0;
  for (const char of text) {
    width += charWidth(char.codePointAt(0) ?? 0);
    if (width > cap) return width;
  }
  return width;
}

/** 表情标记最多这么长（与后端 `sender::EMOTE_TOKEN_MAX_CHARS` 一致）。 */
const EMOTE_TOKEN_MAX_CHARS = 30;

interface ChatToken {
  value: string;
  width: number;
  next: number;
}

/**
 * 从 `start` 读取一个 token（单个码点或完整 `[表情]` 标记）。
 * 直接按字符串下标扫描，避免为超大粘贴内容一次性构造整个码点数组。
 */
function readChatToken(text: string, start: number): ChatToken | null {
  const cp = text.codePointAt(start);
  if (cp === undefined) return null;
  const first = String.fromCodePoint(cp);
  if (first === "[") {
    let cursor = start + 1;
    let interior = 0;
    let value = "[";
    while (cursor < text.length && interior <= EMOTE_TOKEN_MAX_CHARS) {
      const nextCp = text.codePointAt(cursor);
      if (nextCp === undefined) break;
      const next = String.fromCodePoint(nextCp);
      if (next === "]") {
        if (interior === 0) break;
        value += "]";
        let width = 0;
        for (const char of value) width += charWidth(char.codePointAt(0) ?? 0);
        return { value, width, next: cursor + next.length };
      }
      if (next === "[" || interior === EMOTE_TOKEN_MAX_CHARS) break;
      value += next;
      interior += 1;
      cursor += next.length;
    }
  }
  return { value: first, width: charWidth(cp), next: start + first.length };
}

/**
 * 一次输入最多拆成这么多条弹幕（防止把一整本书粘进来刷屏）。
 * 按显示宽度计，与后端 `sender::CHAT_TOTAL_MAX` 保持一致。
 */
export const CHAT_TOTAL_MAX = 2000;

/** 一次输入最多拆成这么多条弹幕，与后端 `sender::CHAT_MAX_CHUNKS` 保持一致。 */
export const CHAT_MAX_CHUNKS = 64;

/** 整段输入是否在总上限内（单条上限由分批逻辑处理）。 */
export function chatWithinTotal(text: string): boolean {
  return chatLength(trimChat(text), CHAT_TOTAL_MAX) <= CHAT_TOTAL_MAX;
}

/** 分批计划里是否存在本地就能发现的问题。 */
export function chatPlanProblem(
  batches: string[],
  maxUnits: number,
): "oversize" | "too_many" | null {
  const limit = Math.max(1, Math.min(CHAT_MAX_LENGTH, Math.floor(maxUnits) || 1));
  if (batches.length > CHAT_MAX_CHUNKS) return "too_many";
  if (batches.some((batch) => chatLength(batch, limit) > limit)) {
    return "oversize";
  }
  return null;
}

/** 输入框单条上限：把配置值夹到 1..`CHAT_MAX_LENGTH`，非法值回退默认。 */
export function chatChunkSize(
  maxUnits: number | null | undefined,
): number {
  return Math.max(
    1,
    Math.min(Math.floor(maxUnits ?? CHAT_MAX_LENGTH) || 1, CHAT_MAX_LENGTH),
  );
}

/** 按后端的预订节奏估算这批弹幕发完需要多少秒（不同内容 1.1 秒，相同内容 5.5 秒）。 */
export function chatPlanDuration(batches: string[], interval = 1.1): number {
  let at = 0;
  let last: number | null = null;
  const recent = new Map<string, number>();
  for (const [index, batch] of batches.entries()) {
    const key = trimChat(batch);
    let next = index === 0 ? 0 : at + interval;
    const previous = recent.get(key);
    if (previous != null) next = Math.max(next, previous + 5.5);
    at = next;
    last = at;
    recent.set(key, at);
  }
  return last ?? 0;
}

/**
 * 把长文本按「单条最多 maxUnits 字宽」预演切成多条。
 *
 * 只用于输入框里提示「会分几条发」，真正发送时服务端还会按同一套规则再切一次。
 * 切分不会把 `[表情]` 标记拆成半截。
 */
export function planChatBatches(text: string, maxUnits: number): string[] {
  const trimmed = trimChat(text);
  if (!trimmed) return [];
  const limit = Math.max(
    1,
    Math.min(CHAT_MAX_LENGTH, Math.floor(maxUnits) || 1),
  );
  const batches: string[] = [];
  let current = "";
  let width = 0;
  let index = 0;
  while (index < trimmed.length) {
    const token = readChatToken(trimmed, index);
    if (!token) break;
    index = token.next;
    if (current && width + token.width > limit) {
      // 与 Rust split_batches 一致：丢掉边界上可能攒出的纯空白分片。
      if (trimChat(current)) batches.push(current);
      current = "";
      width = 0;
    }
    current += token.value;
    width += token.width;
  }
  if (current && trimChat(current)) batches.push(current);
  return batches;
}

/**
 * 按显示宽度上限截断，**不拆开表情标记**（否则会得到 `[doge_金箍][d` 这种半截文本）。
 */
export function clipChat(text: string, maxUnits: number): string {
  if (!(maxUnits > 0)) return "";
  let out = "";
  let units = 0;
  let index = 0;
  while (index < text.length) {
    const token = readChatToken(text, index);
    if (!token) break;
    if (units + token.width > maxUnits) break;
    out += token.value;
    units += token.width;
    index = token.next;
  }
  return out;
}

/** 这条内容能不能放成一条弹幕（显示宽度与单个 token 都过）。 */
export function chatFits(text: string, maxUnits: number): boolean {
  const limit = Math.max(1, Math.min(CHAT_MAX_LENGTH, Math.floor(maxUnits) || 1));
  const batches = planChatBatches(text, limit);
  return batches.length === 1 && chatPlanProblem(batches, limit) === null;
}

/** 表情图地址：只认「看起来是图片」的 http(s) 地址。 */
export function emoteImageUrl(
  raw: string | null | undefined,
): string | undefined {
  const src = safeImageUrl(raw);
  if (!src) return undefined;
  // 颜文字包的 url 字段其实是文字本身，safeImageUrl 会把它当相对路径拼成本地地址，
  // 直接塞进 src 就是一张碎图。这里按扩展名再筛一次。
  return /\.(png|jpe?g|gif|webp|avif|bmp)(?:[?#].*)?$/i.test(src)
    ? src
    : undefined;
}

export function cn(
  ...values: Array<string | false | null | undefined>
): string {
  return values.filter(Boolean).join(" ");
}
