import { beforeEach, describe, expect, it } from "vitest";
import {
  buildEmoteCatalog,
  isLiveTextEmote,
  liveTextPackages,
  loadEmoteCatalog,
  emoteCatalog,
  resetEmoteCatalogs,
} from "./emotes";
import type { EmoticonPackage } from "./types";

const packages: EmoticonPackage[] = [
  {
    id: 1,
    name: "小黄脸",
    kind: 100,
    emoticons: [
      { id: 83964, unique_name: "", text: "[doge_金箍]", url: "https://i0.hdslb.com/bfs/emote/a.png", width: 0, height: 0, perm: 0 },
      { id: 27, unique_name: "", text: "[滑稽]", url: "https://i0.hdslb.com/bfs/emote/b.png", width: 0, height: 0, perm: 0 },
      { id: 26, unique_name: "", text: "[doge]", url: "https://i0.hdslb.com/bfs/emote/c.png", width: 0, height: 0, perm: 0 },
      // 直播面板里的 doge2 能展开；评论区面板里的 [doge]/[喜欢] 不能
      { id: 26, unique_name: "", text: "[doge2]", url: "https://i0.hdslb.com/bfs/emote/c2.png", width: 0, height: 0, perm: 0 },
      { id: 3, unique_name: "", text: "[喜欢]", url: "https://i0.hdslb.com/bfs/emote/d.png", width: 0, height: 0, perm: 0 },
      // 直播间面板没有的节日/活动表情
      { id: 1887, unique_name: "", text: "[福]", url: "https://i0.hdslb.com/bfs/emote/fu.png", width: 0, height: 0, perm: 0 },
      { id: 14476, unique_name: "", text: "[兔年]", url: "https://i0.hdslb.com/bfs/emote/rabbit.png", width: 0, height: 0, perm: 0 },
      // ID 不大但带下划线的 IP 联动包，直播间同样不展开
      { id: 4259, unique_name: "", text: "[原神_哇]", url: "https://i0.hdslb.com/bfs/emote/g.png", width: 0, height: 0, perm: 0 },
      // 赛事/活动表情 ID 很新，实测服务端也不展开
      { id: 152293, unique_name: "", text: "[我们是冠军]", url: "https://i0.hdslb.com/bfs/emote/h.png", width: 0, height: 0, perm: 0 },
    ],
  },
  {
    id: 1,
    name: "通用表情",
    kind: 1,
    emoticons: [
      // 动态大表情：带 unique，第三方客户端发不出去
      { id: 331, unique_name: "official_331", text: "啊", url: "https://i0.hdslb.com/bfs/emote/e.png", width: 200, height: 60, perm: 1 },
    ],
  },
  {
    id: 2,
    name: "tv_小电视",
    kind: 100,
    emoticons: [
      { id: 100, unique_name: "", text: "[tv_doge]", url: "https://i0.hdslb.com/bfs/emote/f.png", width: 0, height: 0, perm: 0 },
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

  it("只把直播间会展开的经典小黄脸摊平成目录", () => {
    const catalog = buildEmoteCatalog(packages);
    expect(catalog["[滑稽]"].url).toBe("https://i0.hdslb.com/bfs/emote/b.png");
    // 直播面板里有 doge2，但没有 doge / 星星眼 / 福 / 兔年
    expect(catalog["[doge2]"].url).toBe("https://i0.hdslb.com/bfs/emote/c2.png");
    expect(catalog["[doge]"]).toBeUndefined();
    expect(catalog["[福]"]).toBeUndefined();
    expect(catalog["[兔年]"]).toBeUndefined();
    // 带下划线的新表情、tv_ 包、动态大表情、颜文字都不进目录
    expect(catalog["[doge_金箍]"]).toBeUndefined();
    expect(catalog["[原神_哇]"]).toBeUndefined();
    expect(catalog["[我们是冠军]"]).toBeUndefined();
    expect(catalog["[tv_doge]"]).toBeUndefined();
    expect(catalog["啊"]).toBeUndefined();
    expect(catalog["( ゜- ゜)つロ"]).toBeUndefined();
  });

  it("过滤后只保留小黄脸包，并且只留可发送的文本表情", () => {
    const live = liveTextPackages(packages);
    expect(live).toHaveLength(1);
    expect(live[0].name).toBe("小黄脸");
    expect(live[0].emoticons.map((emote) => emote.text)).toEqual(["[滑稽]", "[doge2]"]);
    expect(isLiveTextEmote(packages[0].emoticons[0])).toBe(false);
    expect(isLiveTextEmote(packages[0].emoticons[1])).toBe(true);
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
