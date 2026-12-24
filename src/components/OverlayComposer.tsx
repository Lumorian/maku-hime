import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { useStore } from "../store";
import type { Emoticon, RoomState, Snapshot } from "../types";
import {
  CHAT_MAX_CHUNKS,
  CHAT_TOTAL_MAX,
  chatChunkSize,
  chatLength,
  chatPlanDuration,
  chatPlanProblem,
  clipChat,
  cn,
  planChatBatches,
  trimChat,
} from "../util";
import { EmoticonPicker } from "./EmoticonPicker";
import { IconSmile } from "./icons";

interface OverlayComposerProps {
  room: RoomState;
  snapshot: Snapshot;
  locked: boolean;
  onLogin: () => void;
}

/** 发送结果提示的展示时长（bili-dm 同款 4s） */
const FEEDBACK_MS = 4000;

/**
 * 悬浮窗底部的发送条：与 bili-dm 一致——回车发送、右侧显示字数 / 将分几条、
 * 发送结果就地提示 4s，锁定态整条只读并提示解锁。
 *
 * 发送走和主面板同一个 /api/send，服务端会本地回显，所以这里不需要自己插一条。
 */
export function OverlayComposer({
  room,
  snapshot,
  locked,
  onLogin,
}: OverlayComposerProps) {
  const toast = useStore((state) => state.toast);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [hint, setHint] = useState<{ text: string; error: boolean } | null>(
    null,
  );
  const hintTimer = useRef<number | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);

  const loggedIn = snapshot.login.logged_in;
  // 单条上限按 B 站显示宽度算（ASCII 1，汉字/全角/emoji 2，表情按字符累加）。
  const chunkSize = chatChunkSize(snapshot.config.send.max_length);
  const editable = loggedIn && !locked;
  const trimmed = trimChat(text);
  const units = chatLength(trimmed, CHAT_TOTAL_MAX);
  const overTotal = units > CHAT_TOTAL_MAX;
  // 超过总上限时不再做整套分批预演，避免粘贴超大文本卡住渲染。
  const batches = overTotal ? [] : planChatBatches(text, chunkSize);
  const problem = overTotal ? null : chatPlanProblem(batches, chunkSize);
  const overLimit = overTotal || problem !== null;
  const limitMessage = overTotal
    ? `一次最多发送 ${CHAT_TOTAL_MAX} 字宽（按显示宽度计，汉字/全角/emoji 算 2），当前 ${units}`
    : problem === "oversize"
      ? `单条上限 ${chunkSize} 字宽放不下当前内容中的一个字符或表情，请调大单条上限`
      : problem === "too_many"
        ? `一次最多拆成 ${CHAT_MAX_CHUNKS} 条发送，请减少内容或调大单条上限`
        : null;
  // 超字数只拦「发送」：输入框保持可编辑，退格才能把超出的字删掉。
  const sendDisabled = !editable || sending;
  const disabled = sendDisabled || overLimit;

  const clearHintTimer = () => {
    if (hintTimer.current != null) {
      window.clearTimeout(hintTimer.current);
      hintTimer.current = null;
    }
  };

  const flashHint = (next: { text: string; error: boolean } | null) => {
    clearHintTimer();
    setHint(next);
    if (next) {
      hintTimer.current = window.setTimeout(() => {
        setHint(null);
        hintTimer.current = null;
      }, FEEDBACK_MS);
    }
  };

  useEffect(() => clearHintTimer, []);

  /** 锁定 / 退出登录时收起表情面板，避免半开的浮层压在弹幕上 */
  useEffect(() => {
    if (!editable) setPickerOpen(false);
  }, [editable]);

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    const value = trimmed;
    if (!value || !editable || sending) return;
    if (overLimit) {
      flashHint({ text: limitMessage ?? "内容超出限制", error: true });
      return;
    }
    const seconds = Math.ceil(chatPlanDuration(batches));
    setSending(true);
    try {
      const result = await api.send(room.room_id, value);
      setText("");
      flashHint({
        text:
          (result.chunks ?? 1) > 1
            ? `已拆成 ${result.chunks} 条发送（约 ${seconds} 秒）`
            : "已发送",
        error: false,
      });
    } catch (error) {
      const message = error instanceof Error ? error.message : "发送失败";
      flashHint({ text: message, error: true });
      toast("error", message);
    } finally {
      setSending(false);
    }
  };

  /** 大表情点一下直接发；锁定态不让点，避免误触。 */
  const sendEmoticon = async (emoticon: Emoticon) => {
    if (disabled) return;
    try {
      await api.sendEmoticon(room.room_id, emoticon);
    } catch (error) {
      const message = error instanceof Error ? error.message : "表情发送失败";
      flashHint({ text: message, error: true });
      toast("error", message);
    }
  };

  /** 小黄脸这类文本表情插到光标处：一次插好几个再发出去。 */
  const insertEmoticon = (value: string) => {
    if (!value || !editable) return;
    const input = inputRef.current;
    const start = input?.selectionStart ?? text.length;
    const end = input?.selectionEnd ?? start;
    const next = clipChat(
      `${text.slice(0, start)}${value}${text.slice(end)}`,
      CHAT_TOTAL_MAX,
    );
    const caret = Math.min(start + value.length, next.length);
    setText(next);
    flashHint(null);
    requestAnimationFrame(() => {
      input?.focus();
      input?.setSelectionRange(caret, caret);
    });
  };

  const placeholder = locked
    ? "解锁后可发送弹幕"
    : loggedIn
      ? "发送弹幕…"
      : "扫码登录后可发送弹幕";

  return (
    <div className="bd-composer-shell" data-no-drag>
      {pickerOpen && editable && (
        <EmoticonPicker
          key={room.room_id}
          roomId={room.room_id}
          onPick={sendEmoticon}
          onInsert={insertEmoticon}
          onClose={() => setPickerOpen(false)}
        />
      )}
      <form className="bd-composer" onSubmit={submit} data-no-drag>
        <input
          ref={inputRef}
          value={text}
          onChange={(event) => {
            setText(event.target.value);
            if (hint) flashHint(null);
          }}
          // 总上限按显示宽度校验，不设原始字符 maxLength
          readOnly={locked}
          disabled={!loggedIn || sending}
          placeholder={placeholder}
          title={
            locked
              ? "先点右上角锁按钮解锁"
              : limitMessage ??
                (batches.length > 1
                  ? `将自动拆成 ${batches.length} 条发送（每条最多 ${chunkSize} 字宽，约 1.1 秒/条）`
                  : "回车发送")
          }
          aria-label="悬浮窗弹幕输入框"
        />
        {hint ? (
          <span
            className={cn("bd-hint", hint.error && "is-error")}
            title={hint.text}
          >
            {hint.text}
          </span>
        ) : (
          editable &&
          text.length > 0 && (
            <span className="bd-count">
              {batches.length > 1
                ? `${units} 字宽 · ${batches.length} 条`
                : `${units}/${chunkSize}`}
            </span>
          )
        )}
        {editable && (
          <button
            type="button"
            className={cn("bd-emoji", pickerOpen && "is-active")}
            onClick={() => setPickerOpen((open) => !open)}
            title="表情"
            aria-label="表情"
            aria-expanded={pickerOpen}
          >
            <IconSmile size={14} />
          </button>
        )}
        {loggedIn ? (
          <button
            type="submit"
            className="bd-send"
            disabled={disabled || !trimmed}
            title="发送弹幕（回车）"
          >
            发送
          </button>
        ) : (
          <button
            type="button"
            className="bd-send is-login"
            onClick={onLogin}
            title="扫码登录"
          >
            登录
          </button>
        )}
      </form>
    </div>
  );
}
