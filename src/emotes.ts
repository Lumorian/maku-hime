import { useEffect, useSyncExternalStore } from "react";
import { api } from "./api";
import type { ChatEmoticon, EmoticonPackage } from "./types";
import { emoteImageUrl } from "./util";

/**
 * 表情文本 → 表情图（`"[doge_金箍]"` → 图）。
 *
 * 为什么需要它：B 站下发的弹幕只在 `emots` 里给「文本 → 图片」对照表，
 * 而且**只给它在服务端展开过的表情**。装扮包、IP 联动包、部分较新的小黄脸
 * （`[doge_金箍]`、`[牧神记_一剑开皇]`、`[tv_坏笑]`…）不会展开，于是直播间里
 * （包括 B 站官方网页/手机）只剩一串 `[包名_表情名]` 文字。
 *
 * 本客户端能拿到表情面板，所以自己建一份目录：正文里认不出的表情标记，
 * 照目录换成图。这样至少幕姬的三个展示面（面板 / 悬浮窗 / OBS）是对的。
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

/** 把面板里的表情包摊平成「文本 → 图」，只收图片类表情。 */
export function buildEmoteCatalog(packages: EmoticonPackage[]): EmoteCatalog {
  const catalog: EmoteCatalog = {};
  for (const pack of packages) {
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
