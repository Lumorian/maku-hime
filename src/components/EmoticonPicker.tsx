import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import type { Emoticon, EmoticonPackage } from "../types";
import { liveTextPackages } from "../emotes";
import { cn, emoteImageUrl } from "../util";

interface EmoticonPickerProps {
  roomId: number;
  /** 旧的大表情直发入口；过滤后只保留文本表情，保留它兼容现有调用方 */
  onPick: (emoticon: Emoticon) => void | Promise<void>;
  /** 经典小黄脸文本：塞进输入框，可以连着插好几个再一起发 */
  onInsert: (text: string) => void;
  onClose: () => void;
}

/**
 * 表情面板：第一个页签是「全部」，后面按表情包分页签。
 *
 * 只展示 B 站直播间真正会展开的经典小黄脸：通用表情/粉丝团走 `dm_type=1`，
 * 第三方客户端会被 `10203` 拒绝；tv_、热词、IP 联动、装扮包发出去只会显示
 * 方括号文字。过滤逻辑见 `emotes.ts` 的 `liveTextPackages`。
 */
export function EmoticonPicker({ roomId, onPick, onInsert, onClose }: EmoticonPickerProps) {
  const [packages, setPackages] = useState<EmoticonPackage[] | null>(null);
  const [active, setActive] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [sending, setSending] = useState<string[]>([]);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const tabsRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let stopped = false;
    api
      .emoticons(roomId)
      .then((list) => {
        if (stopped) return;
        setPackages(liveTextPackages(list));
        setActive(0);
      })
      .catch((cause: unknown) => {
        if (stopped) return;
        setPackages([]);
        setError(cause instanceof Error ? cause.message : "表情加载失败");
      });
    return () => {
      stopped = true;
    };
  }, [roomId]);

  // 点面板外面或按 Esc 收起
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    const onDown = (event: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(event.target as Node)) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mousedown", onDown);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mousedown", onDown);
    };
  }, [onClose]);

  /** 切页签时把当前页签滚进视野，免得选中的藏在右边看不见。 */
  const revealActiveTab = useCallback((index: number) => {
    const row = tabsRef.current;
    if (!row) return;
    const tab = row.children[index] as HTMLElement | undefined;
    tab?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, []);

  /** 只有一个包时不用再放一个内容相同的「全部」页签。 */
  const tabs = useMemo(() => {
    if (!packages || packages.length === 0) return [];
    if (packages.length === 1) return packages;
    const seen = new Set<string>();
    const all: Emoticon[] = [];
    for (const pack of packages) {
      for (const emoticon of pack.emoticons) {
        const key = `${emoticon.url}|${emoticon.text}`;
        if (seen.has(key)) continue;
        seen.add(key);
        all.push(emoticon);
      }
    }
    return [{ name: "全部", emoticons: all }, ...packages];
  }, [packages]);

  const current = tabs[active] ?? null;

  /**
   * 页签行是横向滚动的：原生滚动条会盖住页签（WebKitGTK 的滚动条是浮在内容上的），
   * 所以整条藏掉（见 CSS），改为滚轮横向滚。
   *
   * 必须挂原生非 passive 监听：React 的 onWheel 走的是 passive 监听，
   * preventDefault 不生效，滚轮会顺带把后面的弹幕墙一起滚走。
   */
  useEffect(() => {
    const row = tabsRef.current;
    if (!row) return;
    const onWheel = (event: WheelEvent) => {
      // 触控板的横向滑动交给浏览器自己处理
      if (Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;
      if (row.scrollWidth <= row.clientWidth + 1) return;
      event.preventDefault();
      row.scrollLeft += event.deltaY;
    };
    row.addEventListener("wheel", onWheel, { passive: false });
    return () => row.removeEventListener("wheel", onWheel);
  }, [tabs.length]);

  const pick = async (emoticon: Emoticon) => {
    // 只有文本的表情（小黄脸 / 颜文字 / 热词）走插入，大表情直接发
    if (!emoticon.unique_name.trim()) {
      if (emoticon.text) onInsert(emoticon.text);
      return;
    }
    const key = `${emoticon.unique_name}-${emoticon.url}`;
    if (sending.includes(key)) return;
    setSending((list) => [...list, key]);
    try {
      await onPick(emoticon);
    } catch {
      // 发送失败的提示由调用方负责（主面板 / 悬浮窗各自弹 toast），这里只负责收起忙碌态
    } finally {
      setSending((list) => list.filter((item) => item !== key));
    }
  };

  return (
    <div
      className="emoticon-pop"
      ref={rootRef}
      role="dialog"
      aria-label="表情面板"
      data-no-drag
    >
      {packages === null && <p className="emoticon-hint">正在加载表情…</p>}

      {error && <p className="emoticon-hint is-error">{error}</p>}

      {packages && packages.length === 0 && !error && (
        <p className="emoticon-hint">没有可发送到直播间的经典小黄脸表情</p>
      )}

      {tabs.length > 0 && (
        <>
          <div className="emoticon-tabs" role="tablist" ref={tabsRef}>
            {tabs.map((pack, index) => (
              <button
                key={`${pack.name}-${index}`}
                type="button"
                role="tab"
                aria-selected={index === active}
                className={cn("emoticon-tab", index === active && "is-active")}
                onClick={() => {
                  setActive(index);
                  revealActiveTab(index);
                }}
                title={pack.name}
              >
                {pack.name}
              </button>
            ))}
          </div>

          <div className="emoticon-grid">
            {current?.emoticons.map((emoticon, index) => {
              // 表情图片地址来自 B 站接口，远端可控，先过白名单
              const src = emoteImageUrl(emoticon.url);
              const key = `${emoticon.unique_name}-${emoticon.url}`;
              const busy = sending.includes(key);
              const isSticker = Boolean(emoticon.unique_name.trim());
              return (
                <button
                  key={`${emoticon.url}-${index}`}
                  type="button"
                  className={cn("emoticon-item", busy && "is-sending", !src && "is-text")}
                  title={
                    isSticker
                      ? `${emoticon.text || emoticon.unique_name}（点击直接发送）`
                      : `${emoticon.text}（点击插入输入框）`
                  }
                  aria-busy={busy}
                  onClick={() => void pick(emoticon)}
                >
                  {src ? (
                    <img src={src} alt={emoticon.text} loading="lazy" referrerPolicy="no-referrer" />
                  ) : (
                    // 颜文字包这类没有图，直接把文字画出来
                    <span className="emoticon-text">{emoticon.text}</span>
                  )}
                </button>
              );
            })}
          </div>

          <p className="emoticon-tip">
            只显示 B 站直播表情面板白名单内、且服务端下发了图片的文本表情。
            `tv_`、热词、IP 联动/装扮包、评论区专属的 `[福]` / `[兔年]` 等已隐藏；
            点一下插入输入框，可以连着插好几个一起发。
          </p>
        </>
      )}
    </div>
  );
}
