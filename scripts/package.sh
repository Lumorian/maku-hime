#!/usr/bin/env bash
# 打「解压即用」的 tar.gz（桌面端 + 可单独跑的本地服务 + 前端静态资源），
# 再用 tauri 打一个 AppImage。
# 用法: bash scripts/package.sh [输出目录]
# 产物:
#   dist-packages/maku-hime-<version>-linux-<arch>.tar.gz
#   dist-packages/maku-hime-<version>-linux-<arch>.AppImage
# 环境变量:
#   MAKU_SKIP_APPIMAGE=1  只出 tar.gz（AppImage 需要联网下载 linuxdeploy，打不出来时用）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

OUT_DIR="${1:-$ROOT/dist-packages}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' src-tauri/Cargo.toml | head -1)"
ARCH="$(uname -m)"
NAME="maku-hime-${VERSION}-linux-${ARCH}"
STAGE="${OUT_DIR}/${NAME}"

if [ ! -d node_modules ]; then
  echo "缺少 node_modules，先执行 npm install" >&2
  exit 1
fi

echo "==> 构建前端"
npm run build

echo "==> 构建 release 二进制（首次会比较久，开了 LTO）"
cargo build --release -p maku-hime -p makuhime-server

echo "==> 组装 ${NAME}"
rm -rf "${STAGE}"
mkdir -p "${STAGE}"
cp target/release/maku-hime "${STAGE}/"
cp target/release/maku-hime-server "${STAGE}/"
cp -r dist "${STAGE}/dist"
cp README.md LICENSE "${STAGE}/"
chmod 755 "${STAGE}/maku-hime" "${STAGE}/maku-hime-server"
chmod 644 "${STAGE}/README.md" "${STAGE}/LICENSE"
chmod -R a+rX "${STAGE}/dist"

cat > "${STAGE}/启动说明.txt" <<'TXT'
maku-hime（幕姬）· 解压即用

桌面应用:
    ./maku-hime                 # 打开控制面板
    ./maku-hime --overlay       # 同时打开悬浮窗

只跑本地服务（浏览器面板 / OBS 浏览器源）:
    ./maku-hime-server --room <房间号> --open
    OBS 浏览器源地址: http://127.0.0.1:3939/obs?room=<房间号>

配置与历史:
    ~/.config/maku-hime/config.toml
    ~/.local/share/maku-hime/history/<房间号>.jsonl

Wayland 穿透无效时可以用 XWayland 启动:
    GDK_BACKEND=x11 ./maku-hime --overlay
TXT

tar -C "${OUT_DIR}" -czf "${STAGE}.tar.gz" "${NAME}"
echo "==> 完成: ${STAGE}.tar.gz"
du -h "${STAGE}.tar.gz"

# ---------------------------------------------------------------- AppImage
#
# tar.gz 是「解压即用」，AppImage 是「双击即用」：系统菜单里有图标、能直接跑。
# 这一步走 tauri 自己的打包链路（targets 里配了 appimage），所以会再编一次
# release 二进制 —— 增量构建，前面 cargo build 已经编好的依赖不会重来。
if [ "${MAKU_SKIP_APPIMAGE:-0}" = "1" ]; then
  echo "==> 已按 MAKU_SKIP_APPIMAGE=1 跳过 AppImage"
else
  echo "==> 打包 AppImage"
  if ./node_modules/.bin/tauri build --bundles appimage; then
    built="$(ls -t target/release/bundle/appimage/*.AppImage 2>/dev/null | head -1 || true)"
    if [ -n "${built}" ]; then
      appimage="${OUT_DIR}/${NAME}.AppImage"
      cp "${built}" "${appimage}"
      chmod 755 "${appimage}"
      echo "==> 完成: ${appimage}"
      du -h "${appimage}"
    else
      echo "警告: tauri build 成功，但没在 target/release/bundle/appimage 下找到 AppImage" >&2
    fi
  else
    # AppImage 打包依赖 linuxdeploy（首次要联网下载），失败不该让已经在手的
    # tar.gz 变废品：这里只警告，退出码仍然成功。
    echo "警告: AppImage 打包失败（多半是 linuxdeploy 下载/执行失败，可重试；" >&2
    echo "      只想出 tar.gz 时加 MAKU_SKIP_APPIMAGE=1）" >&2
  fi
fi
