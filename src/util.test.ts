import { describe, expect, it, vi, afterEach } from "vitest";
import {
  CHAT_RAW_MAX,
  CHAT_TOTAL_MAX,
  chatLength,
  chatWithinTotal,
  emoteImageUrl,
  eventSummary,
  formatCount,
  formatPrice,
  guardClass,
  liveBadge,
  onlineLabel,
  planChatBatches,
  safeImageUrl,
  splitChatText,
  timeAgo,
} from "./util";
import type { Event, RoomState } from "./types";

function room(patch: Partial<RoomState> = {}): RoomState {
  return {
    room_id: 1,
    short_id: 0,
    uid: 2,
    uname: "主播",
    title: "标题",
    area: "分区",
    area_id: 0,
    parent_area: "父分区",
    parent_area_id: 0,
    live_status: 1,
    popularity: 0,
    attention: 0,
    cover: "",
    keyframe: "",
    live_time: "",
    description: "",
    online: null,
    online_text: "",
    connected: false,
    status: "",
    message_count: 0,
    last_event_at: null,
    error: null,
    ...patch,
  };
}

describe("formatCount", () => {
  it("按 B 站习惯缩写，并向下截断", () => {
    expect(formatCount(0)).toBe("0");
    expect(formatCount(9999)).toBe("9999");
    expect(formatCount(10_000)).toBe("1万");
    expect(formatCount(12_345)).toBe("1.2万");
    expect(formatCount(999_999)).toBe("99.9万");
    expect(formatCount(120_000_000)).toBe("1.2亿");
  });

  it("对空值和不合理输入兜底", () => {
    expect(formatCount(null)).toBe("0");
    expect(formatCount(undefined)).toBe("0");
    expect(formatCount(-5)).toBe("0");
  });
});

describe("liveBadge / onlineLabel", () => {
  it("按开播状态给文案", () => {
    expect(liveBadge(room({ live_status: 1 }))).toEqual({ dot: "live", text: "直播中" });
    expect(liveBadge(room({ live_status: 2 })).text).toBe("轮播中");
    expect(liveBadge(room({ live_status: 0 })).dot).toBe("offline");
  });

  it("在线人数优先用官方缩写，其次本地格式化，最后退回人气", () => {
    expect(onlineLabel(room({ online_text: "13万+", online: 130_000 }))).toBe("在线 13万+");
    expect(onlineLabel(room({ online: 12_345 }))).toBe("在线 1.2万");
    expect(onlineLabel(room({ popularity: 1_234_567 }))).toBe("人气 123.4万");
    expect(onlineLabel(room({ live_status: 0 }))).toBe("");
  });
});

describe("eventSummary / formatPrice / guardClass", () => {
  const chat: Event = {
    id: "1",
    ts: 0,
    room_id: 1,
    type: "chat",
    user: {
      uid: 1,
      name: "观众",
      face: "",
      level: 1,
      guard: "none",
      medal: null,
      admin: false,
      vip: false,
      name_color: null,
    },
    text: "你好",
    emoticon: null,
  };

  it("聊天/礼物/醒目留言各有一句摘要", () => {
    expect(eventSummary(chat)).toBe("你好");
    expect(
      eventSummary({
        ...chat,
        type: "gift",
        gift: {
          id: 1,
          name: "辣条",
          num: 3,
          price: 0.1,
          total: 0.3,
          coin: "gold",
          icon: "",
          batch: null,
          action: "投喂",
        },
      } as Event),
    ).toBe("送出 辣条 x3");
  });

  it("价格去掉多余小数", () => {
    expect(formatPrice(30)).toBe("30");
    expect(formatPrice(30.5)).toBe("30.50");
    expect(formatPrice(Number.NaN)).toBe("0");
  });

  it("舰队等级映射到样式类名", () => {
    expect(guardClass("captain")).toBe("guard-captain");
    expect(guardClass("none")).toBe("");
  });
});

describe("timeAgo", () => {
  afterEach(() => vi.useRealTimers());

  it("相对时间按区间文案", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-10-26T12:00:00+08:00"));
    const now = Date.now();
    expect(timeAgo(now)).toBe("刚刚");
    expect(timeAgo(now - 30_000)).toBe("30 秒前");
    expect(timeAgo(now - 5 * 60_000)).toBe("5 分钟前");
    expect(timeAgo(now - 3 * 3600_000)).toBe("3 小时前");
    expect(timeAgo(null)).toBe("—");
  });
});

describe("safeImageUrl", () => {
  it("放行 http(s) 和常见位图的 data URI", () => {
    expect(safeImageUrl("https://i0.hdslb.com/bfs/face/a.jpg")).toBe(
      "https://i0.hdslb.com/bfs/face/a.jpg",
    );
    expect(safeImageUrl("data:image/png;base64,AAA")).toBe("data:image/png;base64,AAA");
  });

  it("挡掉 javascript: / file: / svg 等危险地址", () => {
    expect(safeImageUrl("//i0.hdslb.com/bfs/live/a.jpg")).toBe(
      "https://i0.hdslb.com/bfs/live/a.jpg",
    );
    expect(safeImageUrl("http://i0.hdslb.com/bfs/live/a.jpg")).toBe(
      "http://i0.hdslb.com/bfs/live/a.jpg",
    );
    expect(safeImageUrl("javascript:alert(1)")).toBeUndefined();
    expect(safeImageUrl(" java\nscript:alert(1)")).toBeUndefined();
    expect(safeImageUrl("file:///etc/passwd")).toBeUndefined();
    expect(safeImageUrl("data:image/svg+xml,<svg onload=alert(1)>")).toBeUndefined();
    expect(safeImageUrl("")).toBeUndefined();
    expect(safeImageUrl(null)).toBeUndefined();
  });
});

describe("splitChatText", () => {
  const emote = (text: string, url = "https://i0.hdslb.com/e.png") => ({
    text,
    url,
    width: 20,
    height: 20,
  });

  it("没有表情表时原样返回一段文字", () => {
    expect(splitChatText("[滑稽]哈哈", null)).toEqual([{ kind: "text", value: "[滑稽]哈哈" }]);
    expect(splitChatText("", null)).toEqual([]);
  });

  it("把正文里的表情标记切成图片片段", () => {
    const segments = splitChatText("哈哈[滑稽]再见", [emote("[滑稽]")]);
    expect(segments).toHaveLength(3);
    expect(segments[0]).toEqual({ kind: "text", value: "哈哈" });
    expect(segments[1].kind).toBe("emote");
    expect(segments[2]).toEqual({ kind: "text", value: "再见" });
  });

  it("普通正文里的单字不会被当成表情", () => {
    const segments = splitChatText("你好啊", [], { "啊": emote("啊") });
    expect(segments).toEqual([{ kind: "text", value: "你好啊" }]);
  });

  it("只认完整的方括号标记，普通文字里夹着的单字不渲染", () => {
    const segments = splitChatText("你好啊[滑稽]", [], {
      "啊": emote("啊"),
      "[滑稽]": emote("[滑稽]"),
    });
    expect(segments).toHaveLength(2);
    expect(segments[0]).toEqual({ kind: "text", value: "你好啊" });
    expect(segments[1].kind).toBe("emote");
  });

  it("服务端 emots 里的非方括号键也不渲染", () => {
    const segments = splitChatText("冲鸭", [{ ...emote("冲鸭"), url: "https://i0.hdslb.com/e.png" }]);
    expect(segments).toEqual([{ kind: "text", value: "冲鸭" }]);
  });

  it("长标记优先匹配，不会被短标记吃掉前缀", () => {
    const segments = splitChatText("[doge_金箍]", [emote("[doge]"), emote("[doge_金箍]")]);
    expect(segments).toHaveLength(1);
    expect(segments[0].kind).toBe("emote");
    if (segments[0].kind === "emote") expect(segments[0].emote.text).toBe("[doge_金箍]");
  });

  it("连着多个表情也能全部切出来", () => {
    const segments = splitChatText("[滑稽][doge][滑稽]", [emote("[滑稽]"), emote("[doge]")]);
    expect(segments.every((segment) => segment.kind === "emote")).toBe(true);
    expect(segments).toHaveLength(3);
  });

  it("缺地址的表情当成普通文字，不渲染破图", () => {
    const segments = splitChatText("[滑稽]", [{ ...emote("[滑稽]"), url: "" }]);
    expect(segments).toEqual([{ kind: "text", value: "[滑稽]" }]);
  });
});

describe("splitChatText 与本地表情目录", () => {
  it("emots 里没有的表情，用本地目录补成图", () => {
    const catalog = {
      "[doge_金箍]": {
        text: "[doge_金箍]",
        url: "https://i0.hdslb.com/bfs/emote/aadaca.png",
        width: 0,
        height: 0,
      },
    };
    const segments = splitChatText("[doge_金箍][doge_金箍]", [], catalog);
    expect(segments).toHaveLength(2);
    expect(segments.every((s) => s.kind === "emote")).toBe(true);
  });

  it("B 站给的 emots 优先于本地目录", () => {
    const catalog = {
      "[滑稽]": { text: "[滑稽]", url: "https://i0.hdslb.com/bfs/local.png", width: 0, height: 0 },
    };
    const segments = splitChatText(
      "[滑稽]",
      [{ text: "[滑稽]", url: "https://i0.hdslb.com/bfs/remote.png", width: 20, height: 20 }],
      catalog,
    );
    expect(segments[0]).toMatchObject({
      kind: "emote",
      emote: { url: "https://i0.hdslb.com/bfs/remote.png" },
    });
  });

  it("目录里没有的标记保持原文（不允许出现碎图）", () => {
    const segments = splitChatText("好耶[未知表情]", [], {});
    expect(segments).toEqual([{ kind: "text", value: "好耶[未知表情]" }]);
  });

  it("颜文字这种「url 其实是文字」的条目不会变成碎图", () => {
    expect(emoteImageUrl("( ゜- ゜)つロ")).toBeUndefined();
    expect(emoteImageUrl("https://i0.hdslb.com/bfs/emote/aadaca.png")).toBe(
      "https://i0.hdslb.com/bfs/emote/aadaca.png",
    );
  });
});

describe("长弹幕分批", () => {
  it("短文本保持一条", () => {
    expect(planChatBatches("你好", 20)).toEqual(["你好"]);
    expect(planChatBatches("   ", 20)).toEqual([]);
  });

  it("长文本按 20 字切成多条", () => {
    const batches = planChatBatches("字".repeat(45), 20);
    expect(batches).toHaveLength(3);
    expect(batches.map((batch) => batch.length)).toEqual([20, 20, 5]);
    expect(batches.join("")).toBe("字".repeat(45));
  });

  it("表情链不会拆开标记，也遵守原始字符上限", () => {
    const text = "[滑稽]".repeat(14);
    const batches = planChatBatches(text, 20);
    expect(batches.length).toBeGreaterThanOrEqual(2);
    expect(batches.join("")).toBe(text);
    for (const batch of batches) {
      expect(chatLength(batch)).toBeLessThanOrEqual(20);
      expect(batch.length).toBeLessThanOrEqual(CHAT_RAW_MAX);
      expect(batch.split("[").length).toBe(batch.split("]").length);
    }
  });

  it("整段输入有总上限", () => {
    expect(chatWithinTotal("字".repeat(CHAT_TOTAL_MAX))).toBe(true);
    expect(chatWithinTotal("字".repeat(CHAT_TOTAL_MAX + 1))).toBe(false);
  });
});
