import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { AudienceInfo, RoomState } from "../types";
import { AudiencePanel } from "./AudiencePanel";

const audience = vi.fn();

vi.mock("../api", async () => {
  const actual = await vi.importActual<typeof import("../api")>("../api");
  return {
    ...actual,
    api: {
      ...actual.api,
      audience: (...args: unknown[]) => audience(...args),
    },
  };
});

function room(patch: Partial<RoomState> = {}): RoomState {
  return {
    room_id: 1813444381,
    short_id: 0,
    uid: 123,
    uname: "主播",
    title: "测试直播间",
    area: "虚拟主播",
    area_id: 371,
    parent_area: "虚拟",
    parent_area_id: 9,
    live_status: 1,
    popularity: 0,
    attention: 10,
    cover: "",
    keyframe: "",
    live_time: "",
    description: "",
    online: 3,
    online_text: "3",
    connected: true,
    status: "ok",
    message_count: 0,
    last_event_at: null,
    error: null,
    ...patch,
  };
}

const info: AudienceInfo = {
  online: 3,
  online_text: "3",
  tips: "投喂、发弹幕均可获得贡献值",
  value_text: "贡献值",
  members: [
    {
      rank: 1,
      uid: 1,
      name: "YoiHan",
      face: "",
      score: 128000,
      guard_level: 3,
      wealth_level: 5,
      medal: {
        name: "lumtv",
        level: 15,
        guard_level: 3,
        color_start: 0xff86ae,
        color_end: 0xff6699,
        color_border: 0xff6699,
        is_light: false,
      },
    },
    {
      rank: 2,
      uid: 2,
      name: "Lumorian",
      face: "",
      score: 42,
      guard_level: 0,
      wealth_level: 0,
      medal: null,
    },
  ],
};

describe("AudiencePanel", () => {
  beforeEach(() => {
    audience.mockReset();
  });

  it("展示在线人数、观众、勋章和贡献值", async () => {
    audience.mockResolvedValue(info);

    render(<AudiencePanel room={room()} />);

    expect(await screen.findByText("YoiHan")).toBeInTheDocument();
    expect(audience).toHaveBeenCalledWith(1813444381);
    expect(screen.getByText("房间观众")).toBeInTheDocument();
    expect(screen.getByText("(3)")).toBeInTheDocument();
    expect(screen.getByText("舰长")).toBeInTheDocument();
    expect(screen.getByText("lumtv 15")).toBeInTheDocument();
    expect(screen.getByText("12.8万")).toBeInTheDocument();
    expect(screen.getByText("投喂、发弹幕均可获得贡献值")).toBeInTheDocument();
  });

  it("默认按贡献值降序，点表头可以升序", async () => {
    audience.mockResolvedValue(info);

    render(<AudiencePanel room={room()} />);
    await screen.findByText("YoiHan");

    const names = () => screen.getAllByRole("listitem").map((row) => row.textContent ?? "");
    expect(names()[0]).toContain("YoiHan");
    expect(names()[1]).toContain("Lumorian");

    fireEvent.click(screen.getByRole("button", { name: /贡献值/ }));

    await waitFor(() => {
      expect(names()[0]).toContain("Lumorian");
      expect(names()[1]).toContain("YoiHan");
    });
  });

  it("加载失败时显示重试入口", async () => {
    audience.mockRejectedValueOnce(new Error("观众榜暂时不可用")).mockResolvedValueOnce(info);

    render(<AudiencePanel room={room()} />);

    expect(await screen.findByText("观众榜暂时不可用")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));

    expect(await screen.findByText("YoiHan")).toBeInTheDocument();
    expect(screen.queryByText("观众榜暂时不可用")).not.toBeInTheDocument();
  });

  it("没人上榜时给出空状态", async () => {
    audience.mockResolvedValue({ ...info, online: 0, online_text: "0", members: [] });

    render(<AudiencePanel room={room()} />);

    expect(await screen.findByText("还没有观众上榜")).toBeInTheDocument();
  });

  it("未开播时显示未开播文案", async () => {
    audience.mockResolvedValue({ ...info, online: null, online_text: "", members: [] });

    render(<AudiencePanel room={room({ live_status: 0, online: null, online_text: "" })} />);

    expect(await screen.findByText("直播间未开播")).toBeInTheDocument();
  });
});
