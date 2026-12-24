import { describe, expect, it, vi, afterEach } from "vitest";
import {
  CHAT_MAX_CHUNKS,
  CHAT_MAX_LENGTH,
  CHAT_TOTAL_MAX,
  chatChunkSize,
  chatFits,
  chatLength,
  chatPlanDuration,
  chatPlanProblem,
  chatWithinTotal,
  clipChat,
  trimChat,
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
    expect(liveBadge(room({ live_status: 1 }))).toEqual({
      dot: "live",
      text: "直播中",
    });
    expect(liveBadge(room({ live_status: 2 })).text).toBe("轮播中");
    expect(liveBadge(room({ live_status: 0 })).dot).toBe("offline");
  });

  it("在线人数优先用官方缩写，其次本地格式化，最后退回人气", () => {
    expect(onlineLabel(room({ online_text: "13万+", online: 130_000 }))).toBe(
      "在线 13万+",
    );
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
    expect(safeImageUrl("data:image/png;base64,AAA")).toBe(
      "data:image/png;base64,AAA",
    );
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
    expect(
      safeImageUrl("data:image/svg+xml,<svg onload=alert(1)>"),
    ).toBeUndefined();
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
    expect(splitChatText("[滑稽]哈哈", null)).toEqual([
      { kind: "text", value: "[滑稽]哈哈" },
    ]);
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
    const segments = splitChatText("你好啊", [], { 啊: emote("啊") });
    expect(segments).toEqual([{ kind: "text", value: "你好啊" }]);
  });

  it("只认完整的方括号标记，普通文字里夹着的单字不渲染", () => {
    const segments = splitChatText("你好啊[滑稽]", [], {
      啊: emote("啊"),
      "[滑稽]": emote("[滑稽]"),
    });
    expect(segments).toHaveLength(2);
    expect(segments[0]).toEqual({ kind: "text", value: "你好啊" });
    expect(segments[1].kind).toBe("emote");
  });

  it("服务端 emots 里的非方括号键也不渲染", () => {
    const segments = splitChatText("冲鸭", [
      { ...emote("冲鸭"), url: "https://i0.hdslb.com/e.png" },
    ]);
    expect(segments).toEqual([{ kind: "text", value: "冲鸭" }]);
  });

  it("长标记优先匹配，不会被短标记吃掉前缀", () => {
    const segments = splitChatText("[doge_金箍]", [
      emote("[doge]"),
      emote("[doge_金箍]"),
    ]);
    expect(segments).toHaveLength(1);
    expect(segments[0].kind).toBe("emote");
    if (segments[0].kind === "emote")
      expect(segments[0].emote.text).toBe("[doge_金箍]");
  });

  it("连着多个表情也能全部切出来", () => {
    const segments = splitChatText("[滑稽][doge][滑稽]", [
      emote("[滑稽]"),
      emote("[doge]"),
    ]);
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
      "[滑稽]": {
        text: "[滑稽]",
        url: "https://i0.hdslb.com/bfs/local.png",
        width: 0,
        height: 0,
      },
    };
    const segments = splitChatText(
      "[滑稽]",
      [
        {
          text: "[滑稽]",
          url: "https://i0.hdslb.com/bfs/remote.png",
          width: 20,
          height: 20,
        },
      ],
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

describe("弹幕显示宽度", () => {
  it("按 B 站规则计算宽度", () => {
    expect(chatLength("abc")).toBe(3);
    expect(chatLength("你好")).toBe(4);
    expect(chatLength("😀")).toBe(2);
    expect(chatLength("[滑稽]")).toBe(6);
    expect(chatLength("[abc]")).toBe(5);
    expect(chatLength("Ａ")).toBe(2);
    expect(chatLength("😀".repeat(40))).toBe(CHAT_MAX_LENGTH);
  });
});

describe("长弹幕分批", () => {
  it("短文本保持一条", () => {
    expect(planChatBatches("你好", CHAT_MAX_LENGTH)).toEqual(["你好"]);
    expect(planChatBatches("   ", CHAT_MAX_LENGTH)).toEqual([]);
  });

  it("长文本按 80 显示宽度切成多条", () => {
    // 汉字宽度 2：每条最多 40 个汉字
    const batches = planChatBatches("字".repeat(45), CHAT_MAX_LENGTH);
    expect(batches).toHaveLength(2);
    expect(batches.map((batch) => batch.length)).toEqual([40, 5]);
    expect(batches.join("")).toBe("字".repeat(45));

    const ascii = planChatBatches("a".repeat(161), CHAT_MAX_LENGTH);
    expect(ascii.map((batch) => batch.length)).toEqual([80, 80, 1]);
    expect(ascii.join("")).toBe("a".repeat(161));
  });

  it("表情链不会拆开标记，按字符宽度计入上限", () => {
    const text = "[滑稽]".repeat(14);
    const batches = planChatBatches(text, CHAT_MAX_LENGTH);
    expect(batches).toHaveLength(2);
    expect(batches.map((batch) => chatLength(batch))).toEqual([78, 6]);
    expect(batches.join("")).toBe(text);
    for (const batch of batches) {
      expect(chatLength(batch)).toBeLessThanOrEqual(CHAT_MAX_LENGTH);
      expect(batch.split("[").length).toBe(batch.split("]").length);
    }
  });

  it("整段输入有总上限", () => {
    expect(chatWithinTotal("a".repeat(CHAT_TOTAL_MAX))).toBe(true);
    expect(chatWithinTotal("a".repeat(CHAT_TOTAL_MAX + 1))).toBe(false);
    expect(chatWithinTotal("字".repeat(CHAT_TOTAL_MAX / 2))).toBe(true);
    expect(chatWithinTotal("字".repeat(CHAT_TOTAL_MAX / 2 + 1))).toBe(false);
  });

  it("裁剪空白与 Rust str::trim 对齐", () => {
    expect(trimChat("  \u0085\t弹幕\u3000 ")).toBe("弹幕");
    // BOM 在 JS trim 里会被删，但 Rust 的 White_Space 不包含它
    expect(trimChat("\uFEFF弹幕")).toBe("\uFEFF弹幕");
    expect(chatWithinTotal("a".repeat(CHAT_TOTAL_MAX))).toBe(true);
  });

  it("检测单条 token 超限与拆分条数上限", () => {
    expect(chatPlanProblem(planChatBatches("😀", 1), 1)).toBe("oversize");
    expect(chatPlanProblem(planChatBatches("[滑稽]", 2), 2)).toBe("oversize");
    const tooMany = planChatBatches("a".repeat(CHAT_MAX_CHUNKS + 1), 1);
    expect(chatPlanProblem(tooMany, 1)).toBe("too_many");
    expect(chatPlanProblem(planChatBatches("你好", 80), 80)).toBeNull();
  });

  it("连续空白不会生成纯空白分片", () => {
    const batches = planChatBatches(`a${" ".repeat(160)}b`, 80);
    expect(batches.length).toBeGreaterThan(0);
    for (const batch of batches) expect(trimChat(batch)).not.toBe("");
  });

  it("超大文本提前判定超出总上限", () => {
    expect(chatLength("a".repeat(CHAT_TOTAL_MAX + 1), CHAT_TOTAL_MAX)).toBeGreaterThan(
      CHAT_TOTAL_MAX,
    );
    expect(chatLength("a".repeat(1_000_000), CHAT_TOTAL_MAX)).toBe(CHAT_TOTAL_MAX + 1);
  });

  it("UTF-16 两单元但显示宽度为 1 的字符按 1 计宽", () => {
    const astral = "\u{1D400}"; // 𝐀：Math Bold，East Asian Width 为中性，宽度 1
    expect(chatLength(astral)).toBe(1);
    expect(chatLength(astral.repeat(41), 80)).toBe(41);
    expect(chatWithinTotal(astral.repeat(CHAT_TOTAL_MAX))).toBe(true);
    expect(chatFits(astral.repeat(80), 80)).toBe(true);
    expect(clipChat(astral.repeat(81), 80)).toBe(astral.repeat(80));
  });

  it("同时超条数与单条上限时优先报 too_many，与后端一致", () => {
    const both = ["😀", ...Array.from({ length: CHAT_MAX_CHUNKS }, () => "a")];
    expect(chatPlanProblem(both, 1)).toBe("too_many");
  });

  it("估算发送耗时会把相同内容按 5.5 秒冷却计算", () => {
    expect(chatPlanDuration(["a", "b", "c"])).toBeCloseTo(2.2, 5);
    expect(chatPlanDuration(["a", "a"])).toBeCloseTo(5.5, 5);
    expect(chatPlanDuration(["a", "b", "a"])).toBeCloseTo(5.5, 5);
  });

  it("表情标记解析边界与 Rust 一致", () => {
    const maxEmote = `[${"a".repeat(30)}]`;
    expect(chatLength(maxEmote)).toBe(32);
    // 31 个内部字符不再是表情标记，按普通文本逐字符计宽
    const tooLong = `[${"a".repeat(31)}]`;
    expect(chatLength(tooLong)).toBe(33);
    expect(planChatBatches(tooLong, 80)).toEqual([tooLong]);
    // 嵌套 [ 与空 [] 都不是表情标记
    expect(chatLength("[a[b]")).toBe(5);
    expect(chatLength("[]")).toBe(2);
    // 表情内部可以是星位字符：30 个仍是表情，宽度为 1+30+1
    const astralInside = `[${"\u{1D400}".repeat(30)}]`;
    expect(chatLength(astralInside)).toBe(32);
    expect(clipChat(astralInside, 31)).toBe("");
    expect(clipChat(`${astralInside}a`, 32)).toBe(astralInside);
  });

  it("配置的单条上限经过夹取与非法值回退", () => {
    expect(chatChunkSize(undefined)).toBe(80);
    expect(chatChunkSize(null)).toBe(80);
    expect(chatChunkSize(Number.NaN)).toBe(1);
    expect(chatChunkSize(0)).toBe(1);
    expect(chatChunkSize(-5)).toBe(1);
    expect(chatChunkSize(19.9)).toBe(19);
    expect(chatChunkSize(999)).toBe(80);
    expect(chatChunkSize(Number.POSITIVE_INFINITY)).toBe(80);
  });

  it("clipChat 只按显示宽度截断且不拆表情标记", () => {
    expect(clipChat("ab[滑稽]cd", 8)).toBe("ab[滑稽]");
    expect(clipChat("😀", 1)).toBe("");
    expect(chatFits("a".repeat(80), 80)).toBe(true);
    expect(chatFits("a".repeat(81), 80)).toBe(false);
    expect(chatFits("😀", 1)).toBe(false);
  });
});
