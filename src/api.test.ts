import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, api } from "./api";

function reply(status: number, body: string): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    text: async () => body,
  } as unknown as Response;
}

function mockApi(replyFor: (url: string) => Response) {
  const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url.endsWith("/api/health")) return reply(200, JSON.stringify({ ok: true }));
    return replyFor(url);
  });
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("api 错误处理", () => {
  it("服务端返回纯文本 413 时给出 HTTP 状态，而不是 JSON 解析异常", async () => {
    mockApi(() => reply(413, "Failed to buffer the request body: length limit exceeded"));
    await expect(api.uploadCover(1, { data: "x" })).rejects.toMatchObject({
      name: "ApiError",
      code: "http_error",
      message: "请求失败（HTTP 413）",
    });
  });

  it("JSON 错误保留服务端的 code / message / upstream", async () => {
    mockApi(() =>
      reply(
        400,
        JSON.stringify({
          error: { code: "manage_failed", message: "封面太大", upstream: 60034 },
        }),
      ),
    );
    try {
      await api.uploadCover(1, { data: "x" });
      throw new Error("应该抛错");
    } catch (error) {
      expect(error).toBeInstanceOf(ApiError);
      const apiError = error as ApiError;
      expect(apiError.code).toBe("manage_failed");
      expect(apiError.message).toBe("封面太大");
      expect(apiError.upstream).toBe(60034);
    }
  });

  it("成功响应不是 JSON 时也不把 SyntaxError 原文抛给用户", async () => {
    mockApi(() => reply(200, "<html>oops</html>"));
    await expect(api.state()).rejects.toMatchObject({
      name: "ApiError",
      code: "bad_response",
    });
  });
});
