import { describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import type { RoomState, Snapshot } from "../types";
import { Composer } from "./Header";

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

const snapshot = {
  login: { logged_in: true, uid: 123, uname: "主播", face: "" },
  config: { send: { max_length: 80 } },
} as unknown as Snapshot;

describe("Composer", () => {
  it("超过单条显示宽度时不再禁用，而是提示会自动分批", () => {
    render(<Composer room={room()} snapshot={snapshot} onLogin={() => {}} />);
    const input = screen.getByLabelText("弹幕输入框") as HTMLInputElement;

    fireEvent.change(input, { target: { value: "啊".repeat(22) } });

    // 22 个汉字宽度 44，仍可一条发出
    expect(input).toBeEnabled();
    expect(screen.getByText("44/80")).not.toHaveClass("is-over");
    expect(screen.getByRole("button", { name: "发送" })).toBeEnabled();

    fireEvent.change(input, { target: { value: "啊".repeat(41) } });

    // 41 个汉字宽度 82，拆成 40 + 1 两条
    expect(input).toBeEnabled();
    expect(screen.getByText("82 字宽 · 2 条")).not.toHaveClass("is-over");
    expect(screen.getByRole("button", { name: "发送" })).toBeEnabled();

    fireEvent.change(input, { target: { value: "啊".repeat(20) } });

    expect(input).toHaveValue("啊".repeat(20));
    expect(screen.getByText("40/80")).not.toHaveClass("is-over");
    expect(screen.getByRole("button", { name: "发送" })).toBeEnabled();
  });

  it("只有超过整段总上限时才禁用发送", () => {
    render(<Composer room={room()} snapshot={snapshot} onLogin={() => {}} />);
    const input = screen.getByLabelText("弹幕输入框") as HTMLInputElement;

    fireEvent.change(input, { target: { value: "啊".repeat(1001) } });

    expect(input).toBeEnabled();
    expect(screen.getByRole("button", { name: "发送" })).toBeDisabled();
    expect(input.title).toContain("一次最多发送 2000 字宽");
  });

  it("单条上限放不下 emoji 时本地拦截并提示调整上限", () => {
    const tiny = {
      ...snapshot,
      config: { send: { max_length: 1 } },
    } as unknown as Snapshot;
    render(<Composer room={room()} snapshot={tiny} onLogin={() => {}} />);
    const input = screen.getByLabelText("弹幕输入框") as HTMLInputElement;

    fireEvent.change(input, { target: { value: "😀" } });

    expect(input).toBeEnabled();
    expect(screen.getByRole("button", { name: "发送" })).toBeDisabled();
    expect(input.title).toContain("单条上限 1 字宽放不下");
  });

  it("拆出超过 64 条时本地拦截", () => {
    const tiny = {
      ...snapshot,
      config: { send: { max_length: 2 } },
    } as unknown as Snapshot;
    render(<Composer room={room()} snapshot={tiny} onLogin={() => {}} />);
    const input = screen.getByLabelText("弹幕输入框") as HTMLInputElement;

    fireEvent.change(input, { target: { value: "a".repeat(130) } });

    expect(screen.getByRole("button", { name: "发送" })).toBeDisabled();
    expect(input.title).toContain("一次最多拆成 64 条");
  });
});
