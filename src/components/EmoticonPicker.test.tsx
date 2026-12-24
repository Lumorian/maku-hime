import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { EmoticonPicker } from "./EmoticonPicker";

const emoticons = vi.fn();

vi.mock("../api", async () => {
  const actual = await vi.importActual<typeof import("../api")>("../api");
  return {
    ...actual,
    api: { ...actual.api, emoticons: (...args: unknown[]) => emoticons(...args) },
  };
});

const packages = [
  {
    id: 1,
    name: "小黄脸",
    kind: 100,
    emoticons: [
      {
        id: 27,
        unique_name: "",
        text: "[滑稽]",
        url: "https://i0.hdslb.com/c.png",
        width: 0,
        height: 0,
        perm: 0,
      },
      {
        id: 26,
        unique_name: "",
        text: "[doge]",
        url: "https://i0.hdslb.com/d.png",
        width: 0,
        height: 0,
        perm: 0,
      },
      {
        id: 26,
        unique_name: "",
        text: "[doge2]",
        url: "https://i0.hdslb.com/d2.png",
        width: 0,
        height: 0,
        perm: 0,
      },
      {
        id: 3,
        unique_name: "",
        text: "[喜欢]",
        url: "https://i0.hdslb.com/e.png",
        width: 0,
        height: 0,
        perm: 0,
      },
    ],
  },
  {
    id: 1,
    name: "通用表情",
    kind: 1,
    emoticons: [
      {
        id: 331,
        unique_name: "official_331",
        text: "啊",
        url: "https://i0.hdslb.com/a.png",
        width: 200,
        height: 60,
        perm: 1,
      },
    ],
  },
  {
    id: 2,
    name: "tv_小电视",
    kind: 100,
    emoticons: [
      {
        id: 100,
        unique_name: "",
        text: "[tv_doge]",
        url: "https://i0.hdslb.com/b.png",
        width: 0,
        height: 0,
        perm: 0,
      },
    ],
  },
];

describe("EmoticonPicker", () => {
  beforeEach(() => {
    emoticons.mockReset();
    emoticons.mockResolvedValue(packages);
  });

  it("只展示直播间会展开的经典小黄脸", async () => {
    await act(async () => {
      render(<EmoticonPicker roomId={7734200} onPick={() => {}} onInsert={() => {}} onClose={() => {}} />);
    });

    expect(await screen.findByRole("tab", { name: "小黄脸" })).toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: "通用表情" })).not.toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: "tv_小电视" })).not.toBeInTheDocument();
    expect(screen.getByTitle("[滑稽]（点击插入输入框）")).toBeInTheDocument();
    expect(screen.getByTitle("[doge2]（点击插入输入框）")).toBeInTheDocument();
    // 评论区面板有、直播间面板没有的旧表情也要去掉
    expect(screen.queryByTitle("[doge]（点击插入输入框）")).not.toBeInTheDocument();
    expect(screen.queryByTitle("[喜欢]（点击插入输入框）")).not.toBeInTheDocument();
    // 动态大表情、tv_ 包都不展示
    expect(screen.queryByTitle("啊（点击插入输入框）")).not.toBeInTheDocument();
    expect(screen.queryByTitle("[tv_doge]（点击插入输入框）")).not.toBeInTheDocument();
  });

  it("点击文本表情插进输入框，不直接发送", async () => {
    const onPick = vi.fn();
    const onInsert = vi.fn();
    await act(async () => {
      render(
        <EmoticonPicker
          roomId={7734200}
          onPick={onPick}
          onInsert={onInsert}
          onClose={() => {}}
        />,
      );
    });

    await act(async () => {
      fireEvent.click(await screen.findByTitle("[滑稽]（点击插入输入框）"));
    });

    expect(onInsert).toHaveBeenCalledWith("[滑稽]");
    expect(onPick).not.toHaveBeenCalled();
  });

  it("没有可发送的经典小黄脸时给出提示", async () => {
    emoticons.mockResolvedValue([packages[1], packages[2]]);
    await act(async () => {
      render(<EmoticonPicker roomId={7734200} onPick={() => {}} onInsert={() => {}} onClose={() => {}} />);
    });

    expect(await screen.findByText("没有可发送到直播间的经典小黄脸表情")).toBeInTheDocument();
    expect(screen.queryByRole("tablist")).not.toBeInTheDocument();
  });

  it("加载失败时给出原因而不是空白面板", async () => {
    emoticons.mockRejectedValue(new Error("账号未登录"));
    await act(async () => {
      render(<EmoticonPicker roomId={7734200} onPick={() => {}} onInsert={() => {}} onClose={() => {}} />);
    });

    expect(await screen.findByText("账号未登录")).toBeInTheDocument();
  });
});
