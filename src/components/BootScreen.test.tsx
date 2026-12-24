import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen } from "@testing-library/react";
import { BootScreen } from "./BootScreen";

function reply(status: number, body: unknown): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
    text: async () => JSON.stringify(body),
  } as unknown as Response;
}

function stubs() {
  // jsdom 的 AbortSignal 不一定有 timeout，这里只需要它能被传进 fetch
  vi.stubGlobal("AbortSignal", { timeout: () => undefined });
}

beforeEach(() => {
  (window as unknown as { __MAKU_HIME_PORT__?: number }).__MAKU_HIME_PORT__ = 3939;
  stubs();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  delete (window as unknown as { __MAKU_HIME_PORT__?: number }).__MAKU_HIME_PORT__;
});

describe("BootScreen", () => {
  it("刚打开不说话，卡满 5 秒才自己诊断", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("fetch", vi.fn(async () => reply(200, { ok: true })));
    render(<BootScreen />);
    expect(screen.getByText(/正在连接本地服务/)).toBeInTheDocument();
    expect(screen.queryByText(/连接诊断/)).toBeNull();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(screen.getByText(/连接诊断/)).toBeInTheDocument();
    // 两个候选（注入端口 + 同源）都探一次
    expect(screen.getByText("http://127.0.0.1:3939/api/health")).toBeInTheDocument();
    expect(screen.getByText("/api/health")).toBeInTheDocument();
  });

  it("被来源校验拒掉时把 403 和错误码摊开给用户看", async () => {
    vi.useFakeTimers();
    const fetchMock = vi.fn(async () =>
      reply(403, {
        error: { code: "forbidden_origin", message: "只允许本机页面访问该接口" },
      }),
    );
    vi.stubGlobal("fetch", fetchMock);
    render(<BootScreen />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });

    const items = screen.getAllByRole("listitem");
    expect(items).toHaveLength(2);
    for (const item of items) {
      expect(item).toHaveTextContent("HTTP 403 forbidden_origin");
      expect(item).toHaveTextContent("只允许本机页面访问该接口");
    }
    // 令牌与端口信息也一起报出来，方便对症下药
    expect(screen.getByText("3939")).toBeInTheDocument();
    expect(screen.getByText(/没有访问令牌/)).toBeInTheDocument();
  });

  it("服务通了就提示问题可能出在 WebSocket", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("fetch", vi.fn(async () => reply(200, { ok: true })));
    render(<BootScreen />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(screen.getAllByText("正常")).toHaveLength(2);
    expect(screen.getByText(/WebSocket 没能建立/)).toBeInTheDocument();
  });

  it("连不上时说清楚是网络层失败", async () => {
    vi.useFakeTimers();
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => {
        throw new TypeError("Load failed");
      }),
    );
    render(<BootScreen />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(screen.getAllByText(/连不上（Load failed）/)).toHaveLength(2);
  });
});
