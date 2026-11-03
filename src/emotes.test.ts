import { beforeEach, describe, expect, it } from "vitest";
import { buildEmoteCatalog, loadEmoteCatalog, emoteCatalog, resetEmoteCatalogs } from "./emotes";
import type { EmoticonPackage } from "./types";

const packages: EmoticonPackage[] = [
  {
    id: 1,
    name: "小黄脸",
    kind: 100,
    emoticons: [
      { id: 83964, unique_name: "", text: "[doge_金箍]", url: "https://i0.hdslb.com/bfs/emote/a.png", width: 0, height: 0, perm: 0 },
      { id: 27, unique_name: "", text: "[滑稽]", url: "https://i0.hdslb.com/bfs/emote/b.png", width: 0, height: 0, perm: 0 },
    ],
  },
  {
    id: 4,
    name: "颜文字",
    kind: 100,
    emoticons: [
      // 颜文字包的 url 字段就是文字本身，没有图
      { id: 2185, unique_name: "", text: "( ゜- ゜)つロ", url: "( ゜- ゜)つロ", width: 0, height: 0, perm: 0 },
    ],
  },
];

describe("表情目录", () => {
  beforeEach(() => resetEmoteCatalogs());

  it("把面板摊平成 文本 → 图，跳过没有图的表情", () => {
    const catalog = buildEmoteCatalog(packages);
    expect(catalog["[doge_金箍]"].url).toBe("https://i0.hdslb.com/bfs/emote/a.png");
    expect(catalog["[滑稽]"].url).toBe("https://i0.hdslb.com/bfs/emote/b.png");
    expect(catalog["( ゜- ゜)つロ"]).toBeUndefined();
  });

  it("没加载过就是空目录，且引用稳定", () => {
    expect(emoteCatalog(1)).toBe(emoteCatalog(1));
    expect(Object.keys(emoteCatalog(1))).toHaveLength(0);
  });

  it("未登录时拉取失败不抛错、也不写缓存", async () => {
    loadEmoteCatalog(7);
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(Object.keys(emoteCatalog(7))).toHaveLength(0);
  });
});
