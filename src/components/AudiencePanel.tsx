import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { api } from "../api";
import type { AudienceInfo, AudienceMedal, AudienceMember, RoomState } from "../types";
import { clockOf, cn, formatCount, safeImageUrl } from "../util";
import { IconRefresh, IconUsers } from "./icons";

const REFRESH_MS = 30_000;

const GUARD_NAMES: Record<number, string> = {
  1: "总督",
  2: "提督",
  3: "舰长",
};

/** B 站勋章颜色是 0xRRGGBB 整数，坏了就退回主题色。 */
function medalColor(value: number, fallback: string): string {
  if (!Number.isFinite(value) || value <= 0) return fallback;
  return `#${(Math.floor(value) & 0xffffff).toString(16).padStart(6, "0")}`;
}

function medalStyle(medal: AudienceMedal): CSSProperties {
  const start = medalColor(medal.color_start, "#ff86ae");
  const end = medalColor(medal.color_end, "#ff6699");
  return {
    background: `linear-gradient(135deg, ${start}, ${end})`,
    borderColor: medalColor(medal.color_border, start),
    color: medal.is_light ? "#3a2530" : "#fff",
  };
}

function initialOf(name: string): string {
  return Array.from(name.trim())[0] ?? "?";
}

function MemberAvatar({ member }: { member: AudienceMember }) {
  const [broken, setBroken] = useState(false);
  const src = safeImageUrl(member.face);
  return (
    <span className="audience-avatar" aria-hidden="true">
      {src && !broken ? (
        <img
          src={src}
          alt=""
          loading="lazy"
          referrerPolicy="no-referrer"
          onError={() => setBroken(true)}
        />
      ) : (
        <span>{initialOf(member.name)}</span>
      )}
    </span>
  );
}

function MemberRow({ member, rank }: { member: AudienceMember; rank: number }) {
  const guard = GUARD_NAMES[member.guard_level];
  return (
    <li className="audience-row">
      <span className={cn("audience-rank", rank <= 3 && "is-top")}>{rank}</span>
      <MemberAvatar member={member} />
      <span className="audience-person">
        <span className="audience-name-line">
          {guard && (
            <span className={`audience-guard guard-${member.guard_level}`} title={guard}>
              {guard}
            </span>
          )}
          {member.wealth_level > 0 && (
            <span className="audience-wealth" title={`荣耀等级 ${member.wealth_level}`}>
              {member.wealth_level}
            </span>
          )}
          <span className="audience-name" title={member.name}>
            {member.name}
          </span>
          {member.medal && (
            <span className="audience-medal" style={medalStyle(member.medal)} title={member.medal.name}>
              {member.medal.name} {member.medal.level}
            </span>
          )}
        </span>
      </span>
      <span className="audience-score" title={`贡献值 ${member.score}`}>
        {formatCount(member.score)}
      </span>
    </li>
  );
}

function Skeleton() {
  return (
    <ul className="audience-list is-skeleton" aria-hidden="true">
      {Array.from({ length: 6 }, (_, index) => (
        <li className="audience-row" key={index}>
          <span className="audience-rank">–</span>
          <span className="audience-avatar" />
          <span className="audience-skeleton-name" />
          <span className="audience-skeleton-score" />
        </li>
      ))}
    </ul>
  );
}

export interface AudiencePanelProps {
  room: RoomState | null;
}

/**
 * 右侧「房间观众」栏：对应 B 站官方直播间的在线榜。
 * 只有在线榜有公开接口，日榜 / 周榜 / 月榜不做假页面。
 */
export function AudiencePanel({ room }: AudiencePanelProps) {
  const roomId = room?.room_id ?? null;
  const [info, setInfo] = useState<AudienceInfo | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [updatedAt, setUpdatedAt] = useState<number | null>(null);
  const [descending, setDescending] = useState(true);
  const sequence = useRef(0);

  const load = useCallback(async () => {
    if (roomId == null) return;
    const ticket = ++sequence.current;
    setLoading(true);
    try {
      const next = await api.audience(roomId);
      if (ticket !== sequence.current) return;
      setInfo(next);
      setError(null);
      setUpdatedAt(Date.now());
    } catch (cause) {
      if (ticket !== sequence.current) return;
      setError(cause instanceof Error ? cause.message : "观众榜加载失败");
    } finally {
      if (ticket === sequence.current) setLoading(false);
    }
  }, [roomId]);

  useEffect(() => {
    if (roomId == null) return;
    // 放到下一个宏任务里再取，避免在 effect 里同步 setState 触发级联渲染
    const kickoff = window.setTimeout(() => void load(), 0);
    const timer = window.setInterval(() => void load(), REFRESH_MS);
    return () => {
      window.clearTimeout(kickoff);
      window.clearInterval(timer);
      sequence.current += 1;
    };
  }, [roomId, load]);

  const members = useMemo(() => {
    const rows = [...(info?.members ?? [])];
    rows.sort((left, right) => {
      const diff = descending ? right.score - left.score : left.score - right.score;
      return diff !== 0 ? diff : left.rank - right.rank;
    });
    return rows;
  }, [info, descending]);

  const onlineText =
    info?.online_text?.trim() ||
    (info?.online != null ? formatCount(info.online) : "") ||
    room?.online_text?.trim() ||
    (room?.online != null ? formatCount(room.online) : "");

  const valueText = info?.value_text?.trim() || "贡献值";
  const tips = info?.tips?.trim() || "投喂、发弹幕均可获得贡献值";
  const knownOnline = info?.online ?? room?.online ?? null;
  const waitingRoster = room?.live_status === 1 && (knownOnline ?? 0) > 0;

  return (
    <aside className="audience-panel" aria-label="房间观众" aria-busy={loading}>
      <div className="audience-head">
        <div className="audience-title">
          <IconUsers size={15} />
          <span>房间观众</span>
          {onlineText && <span className="audience-total">({onlineText})</span>}
        </div>
        <button
          type="button"
          className="audience-refresh"
          onClick={() => void load()}
          disabled={roomId == null || loading}
          title="刷新观众榜"
          aria-label="刷新观众榜"
        >
          <IconRefresh size={14} className={cn(loading && "is-spinning")} />
        </button>
      </div>

      <div className="audience-board">
        <span className="audience-tab is-active" role="tab" aria-selected="true">
          在线榜
        </span>
        <button
          type="button"
          className="audience-sort"
          onClick={() => setDescending((value) => !value)}
          title={`按${valueText}排序`}
          disabled={members.length < 2}
        >
          {valueText}
          <span aria-hidden="true">{descending ? "↓" : "↑"}</span>
        </button>
      </div>

      <p
        className="audience-tip"
        title="贡献值来自直播间投喂、点赞和弹幕等互动，数据由 B 站提供"
      >
        <span>{tips}</span>
      </p>

      {error && (
        <div className={cn("audience-error", info && "is-inline")}>
          <span title={error}>{error}</span>
          <button type="button" onClick={() => void load()} disabled={loading}>
            重试
          </button>
        </div>
      )}

      {loading && !info ? (
        <Skeleton />
      ) : members.length > 0 ? (
        <ul className="audience-list">
          {members.map((member, index) => (
            <MemberRow key={`${member.uid}-${member.rank}`} member={member} rank={index + 1} />
          ))}
        </ul>
      ) : (
        !error && (
          <div className="audience-empty">
            <IconUsers size={24} />
            <p>
              {room && room.live_status !== 1
                ? "直播间未开播"
                : waitingRoster
                  ? "在线观众名单同步中"
                  : "还没有观众上榜"}
            </p>
            <span>
              {waitingRoster ? "官方接口暂未返回名单，稍后会自动刷新" : "投喂、发弹幕就能出现在这里"}
            </span>
          </div>
        )
      )}

      <div className="audience-foot">
        <span>每 30 秒刷新</span>
        {updatedAt != null && <span>更新于 {clockOf(updatedAt)}</span>}
      </div>
    </aside>
  );
}
