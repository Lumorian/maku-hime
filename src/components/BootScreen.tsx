import { useCallback, useEffect, useState } from "react";
import { connectionInfo, probeHealth, type HealthProbe } from "../api";

/**
 * 启动页：拿到第一份快照之前显示。
 *
 * 卡住 5 秒还没连上就自动做一次连接诊断，把「卡在哪一步」直接摊开：
 * 端口有没有注入、服务有没有起、是不是被来源校验 / 令牌挡回来了。
 * 桌面端的页面来源是 tauri://localhost，这种失败的原始信息只会出现在
 * webview 的 devtools 里，用户看不到 —— 所以只能由页面自己说出来。
 */
export function BootScreen() {
  const [probes, setProbes] = useState<HealthProbe[] | null>(null);
  const [checking, setChecking] = useState(false);

  const diagnose = useCallback(async () => {
    setChecking(true);
    try {
      setProbes(await probeHealth());
    } finally {
      setChecking(false);
    }
  }, []);

  useEffect(() => {
    // 正常情况服务在 1 秒内就起来了，没人会看见这段
    const timer = window.setTimeout(() => void diagnose(), 5000);
    return () => window.clearTimeout(timer);
  }, [diagnose]);

  const info = connectionInfo();
  const healthy = probes?.some((probe) => probe.ok) ?? false;

  return (
    <div className="boot">
      <div className="boot-inner">
        <p>正在连接本地服务…</p>
        <p className="boot-hint">
          如果一直停在这里，请确认 maku-hime 服务已启动。
        </p>
        {probes && (
          <div className="boot-diag">
            <div className="boot-diag-head">
              <span>连接诊断</span>
              <button
                type="button"
                className="boot-diag-retry"
                onClick={() => void diagnose()}
                disabled={checking}
              >
                {checking ? "检查中…" : "重新检查"}
              </button>
            </div>
            <ul>
              {probes.map((probe) => (
                <li key={probe.url} className={probe.ok ? "ok" : "bad"}>
                  <code>{probe.url}</code>
                  <span>{probe.detail}</span>
                </li>
              ))}
            </ul>
            <p className="boot-diag-meta">
              页面来源 <code>{info.origin}</code>，服务端口{" "}
              <code>{info.port ?? "未注入"}</code>，
              {info.hasToken ? "已拿到访问令牌" : "没有访问令牌"}
            </p>
            {healthy ? (
              <p className="boot-diag-tip">
                服务是通的，可能是 WebSocket 没能建立 —— 关掉窗口重开一次试试。
              </p>
            ) : (
              <p className="boot-diag-tip">
                全是 HTTP 403 forbidden_origin 时，说明本机来源校验把页面挡了（旧版本
                maku-hime 的已知问题，升级即可）；连不上则说明服务没起来或端口不对。
              </p>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
