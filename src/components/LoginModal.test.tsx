import { describe, expect, it, vi } from "vitest";
import { render, waitFor } from "@testing-library/react";
import { api } from "../api";
import { LoginModal } from "./LoginModal";

vi.mock("qrcode", () => ({
  default: { toCanvas: vi.fn().mockResolvedValue(undefined) },
}));

vi.mock("../api", () => ({
  api: {
    qrCode: vi.fn(),
    qrPoll: vi.fn(),
  },
}));

describe("LoginModal", () => {
  it("二维码过期后自动换一张新码继续等待扫码", async () => {
    vi.mocked(api.qrCode)
      .mockResolvedValueOnce({ url: "https://example.test/qr-1", qrcode_key: "old-key" })
      .mockResolvedValueOnce({ url: "https://example.test/qr-2", qrcode_key: "new-key" });
    vi.mocked(api.qrPoll).mockResolvedValue({
      status: "expired",
      message: "二维码已过期",
    });

    render(<LoginModal onClose={() => {}} />);

    await waitFor(() => expect(api.qrCode).toHaveBeenCalledTimes(2), { timeout: 5000 });
    expect(api.qrCode).toHaveBeenCalledTimes(2);
  });
});
