import { useEffect, useSyncExternalStore } from "react";
import { api } from "./api";
import type { ChatEmoticon, Emoticon, EmoticonPackage } from "./types";
import { emoteImageUrl } from "./util";

/**
 * 表情文本 → 表情图（`"[滑稽]"` → 图）。
 *
 * B 站下发的弹幕只在 `emots` 里给「文本 → 图片」对照表，而且只给它
 * 服务端展开过的表情。本目录是兜底：当 `emots` 缺失时，把**直播间确实会
 * 展开的经典小黄脸**换成图。装扮包、IP 联动包、`tv_` 系列、动态大表情
 * 不在这里——它们发到 B 站直播间只会显示方括号文字，幕姬也不应替它们
 * 伪造一张图。
 */
export type EmoteCatalog = Record<string, ChatEmoticon>;

/** 空目录的稳定引用：useSyncExternalStore 每次返回新对象会死循环。 */
const EMPTY: EmoteCatalog = {};

const catalogs = new Map<number, EmoteCatalog>();
const loading = new Set<number>();
const listeners = new Set<() => void>();

function notify(): void {
  for (const listener of listeners) listener();
}

/**
 * B 站直播间真正会展开的文本表情。
 *
 * 这段列表来自 2026-11-18 实际打开 B 站直播间「表情包」面板后，
 * 面板里全部 82 个纯方括号文本表情（不含动态大表情、装扮包、
 * 紫罗兰/喵/拜年纪等带展示名的包）。评论区 `GetEmoticons` 返回的
 * 227 个小黄脸里，有大量只在评论区可用、直播间不展开的条目：
 * `[福]`、`[兔年]`、`[doge]`、`[星星眼]`、`[喜欢]` 等都不在直播
 * 面板里，发出去只会显示方括号文字。
 *
 * 因此这里以 B 站直播面板为唯一白名单，而不是用 ID / 下划线猜测。
 */
const LIVE_PACKAGE_ID = 1;
const LIVE_PACKAGE_KIND = 100;
const LIVE_TEXT = /^\[[^[\]]{1,30}\]$/;
const LIVE_TEXT_ALLOW = new Set([
  "[OH]",
  "[OK]",
  "[dog]",
  "[doge2]",
  "[一般]",
  "[三星堆]",
  "[不行]",
  "[亲亲]",
  "[保佑]",
  "[偷笑]",
  "[傲娇]",
  "[再见]",
  "[冷]",
  "[出窍]",
  "[加油]",
  "[可怜]",
  "[吃瓜]",
  "[吐了啊]",
  "[吓]",
  "[呆]",
  "[哇]",
  "[哈欠]",
  "[响指]",
  "[喝彩]",
  "[嘘]",
  "[囧]",
  "[墨镜]",
  "[大哭]",
  "[大笑]",
  "[奸笑]",
  "[妙]",
  "[委屈]",
  "[嫌弃]",
  "[害羞]",
  "[微笑]",
  "[惊喜]",
  "[惊讶]",
  "[手机]",
  "[抓狂]",
  "[抱抱]",
  "[抱拳]",
  "[捂脸2]",
  "[捂脸]",
  "[摊手]",
  "[撇嘴]",
  "[无语]",
  "[歪嘴笑]",
  "[比心]",
  "[汤圆]",
  "[波吉]",
  "[泼水]",
  "[流汗]",
  "[滑稽]",
  "[热]",
  "[爱]",
  "[牛]",
  "[瓜子]",
  "[生气]",
  "[生病]",
  "[疼]",
  "[白眼]",
  "[笑]",
  "[笑哭]",
  "[给力]",
  "[耶]",
  "[花]",
  "[藏狐]",
  "[虎年]",
  "[调皮]",
  "[赞]",
  "[跪了]",
  "[酸]",
  "[金钱豹]",
  "[问号]",
  "[防护]",
  "[阴险]",
  "[难过]",
  "[鬼魂]",
  "[鼓掌]",
  "[鼠]",
  "[鼻子]",
  "[龇牙]",
]);

/** 是否是「发到 B 站直播间后会被服务端展开」的文本表情。 */
export function isLiveTextEmote(emote: Emoticon): boolean {
  const text = emote.text?.trim() ?? "";
  if (!LIVE_TEXT.test(text)) return false;
  if (emote.unique_name.trim()) return false;
  return LIVE_TEXT_ALLOW.has(text);
}

/** 只保留可发送的经典小黄脸包；没有可发送表情时返回空数组。 */
export function liveTextPackages(packages: EmoticonPackage[]): EmoticonPackage[] {
  return packages
    .filter((pack) => pack.id === LIVE_PACKAGE_ID && pack.kind === LIVE_PACKAGE_KIND)
    .map((pack) => ({
      ...pack,
      emoticons: pack.emoticons.filter(isLiveTextEmote),
    }))
    .filter((pack) => pack.emoticons.length > 0);
}

/** 把面板里的表情包摊平成「文本 → 图」，只收可发送的经典文本表情。 */
export function buildEmoteCatalog(packages: EmoticonPackage[]): EmoteCatalog {
  const catalog: EmoteCatalog = {};
  for (const pack of liveTextPackages(packages)) {
    for (const emote of pack.emoticons) {
      const text = emote.text?.trim();
      // 颜文字包的 url 字段其实是文字本身，没有图可换
      const url = emoteImageUrl(emote.url);
      if (!text || !url) continue;
      // 同一个文本可能出现在多个包里，先到先得（面板顺序即优先级）
      if (catalog[text]) continue;
      catalog[text] = {
        text,
        url,
        width: emote.width,
        height: emote.height,
      };
    }
  }
  return catalog;
}

/** 已经拿到的目录（没有就是空对象，引用稳定）。 */
export function emoteCatalog(roomId: number): EmoteCatalog {
  return catalogs.get(roomId) ?? EMPTY;
}

/** 拉一次表情面板，成功后写进目录并通知订阅者。失败静默（未登录时本来就没有）。 */
export function loadEmoteCatalog(roomId: number): void {
  if (catalogs.has(roomId) || loading.has(roomId)) return;
  loading.add(roomId);
  void api
    .emoticons(roomId)
    .then((packages) => {
      catalogs.set(roomId, buildEmoteCatalog(packages));
      notify();
    })
    .catch(() => {
      // 未登录 / 接口抽风：不缓存失败结果，下次挂载再试
    })
    .finally(() => {
      loading.delete(roomId);
    });
}

/** 测试用：清空缓存。 */
export function resetEmoteCatalogs(): void {
  catalogs.clear();
  loading.clear();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** 订阅某个房间的表情目录：挂载时自动拉取，拿到后触发重渲染。 */
export function useEmoteCatalog(roomId: number): EmoteCatalog {
  const catalog = useSyncExternalStore(
    subscribe,
    () => emoteCatalog(roomId),
    () => EMPTY,
  );
  useEffect(() => {
    loadEmoteCatalog(roomId);
  }, [roomId]);
  return catalog;
}
