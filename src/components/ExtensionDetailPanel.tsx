import { ArrowLeft, Check, Film, Loader2, Play, Star, Tv } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import {
  enrichTitleMetadata,
  markEpisodeWatched,
  type EnrichedMetadata,
} from "../lib/features";
import { formatProgressPct, formatSeconds } from "../lib/format";
import {
  extGetDetail,
  extGetVideoList,
  type ExtDetail,
  type ExtEpisode,
  type ExtInstalledEntry,
  type ExtVideoSource,
} from "../types/extensions";
import type { QualityBadge, StreamSource, StreamType } from "../types/media";
import { useAppStore } from "../store/useAppStore";
import { PlaylistPickerButton } from "./PlaylistPickerButton";

interface ExtensionDetailPanelProps {
  extension: ExtInstalledEntry;
  itemUrl: string;
  itemTitle: string;
  itemPoster?: string;
  initialEpisodeKey?: string;
  backLabel?: string;
  onBack: () => void;
}

function inferStreamType(url: string): StreamType {
  const lower = url.toLowerCase();
  if (lower.includes(".m3u8")) return "hls";
  return "mp4";
}

function inferQualityBadge(quality: string): QualityBadge {
  const lower = quality.toLowerCase();
  if (lower.includes("2160") || lower.includes("4k")) return "4K";
  if (lower.includes("1080")) return "1080p";
  if (lower.includes("720")) return "720p";
  if (lower.includes("480") || lower.includes("360") || lower.includes("sd")) return "SD";
  return "HLS";
}

function parseEpNumber(name: string, fallbackIdx: number): number {
  const m = /\b(?:ep(?:isode)?\s*|#)(\d+(?:\.\d+)?)\b/i.exec(name);
  if (m && m[1]) {
    const parsed = Math.floor(Number(m[1]));
    if (Number.isFinite(parsed) && parsed > 0) return parsed;
  }
  const trailing = /(\d+)\s*$/.exec(name.trim());
  if (trailing && trailing[1]) {
    const parsed = Number(trailing[1]);
    if (Number.isFinite(parsed) && parsed > 0 && parsed < 5000) return parsed;
  }
  return fallbackIdx + 1;
}

export function ExtensionDetailPanel({
  extension,
  itemUrl,
  itemTitle,
  itemPoster,
  initialEpisodeKey,
  backLabel = "Back",
  onBack,
}: ExtensionDetailPanelProps) {
  const { history, playStreamRequest, refreshAll, pushToast } = useAppStore();

  const pluginId = `ext:${extension.id}`;

  const [detail, setDetail] = useState<ExtDetail | null>(null);
  const [enriched, setEnriched] = useState<EnrichedMetadata | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(true);
  const [detailError, setDetailError] = useState<string | null>(null);

  const [selectedEpisode, setSelectedEpisode] = useState<ExtEpisode | null>(null);
  const [videos, setVideos] = useState<ExtVideoSource[]>([]);
  const [loadingVideos, setLoadingVideos] = useState(false);
  const [videoError, setVideoError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    setLoadingDetail(true);
    setDetailError(null);
    setDetail(null);
    setEnriched(null);
    setSelectedEpisode(null);
    setVideos([]);
    setVideoError(null);

    void extGetDetail(extension.id, itemUrl)
      .then((res) => {
        if (!active) return;
        setDetail(res);
        // Enrich metadata for Simkl/IMDb ID linking & AniSkip
        void enrichTitleMetadata(res.name || itemTitle, undefined, "anime")
          .then((meta) => {
            if (active) setEnriched(meta);
          })
          .catch(() => {});

        if (res.episodes.length > 0) {
          const initial =
            (initialEpisodeKey
              ? res.episodes.find((ep) => ep.url === initialEpisodeKey)
              : undefined) ?? res.episodes[0];
          if (initial) handleSelectEpisode(initial, true);
        }
      })
      .catch((err: unknown) => {
        if (active) {
          setDetailError(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => {
        if (active) setLoadingDetail(false);
      });

    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [extension.id, itemUrl, initialEpisodeKey]);

  const handleSelectEpisode = (ep: ExtEpisode, silent = false) => {
    setSelectedEpisode(ep);
    setLoadingVideos(true);
    setVideoError(null);
    setVideos([]);
    void extGetVideoList(extension.id, ep.url)
      .then((list) => {
        setVideos(list);
        if (list.length === 0 && !silent) {
          pushToast("info", "No playable streams returned for this episode");
        }
      })
      .catch((err: unknown) => {
        const msg = err instanceof Error ? err.message : String(err);
        setVideoError(msg);
        if (!silent) pushToast("error", "Stream resolve failed", msg);
      })
      .finally(() => {
        setLoadingVideos(false);
      });
  };

  const selectedEpHistory = useMemo(() => {
    if (!selectedEpisode) return null;
    return (
      history.find(
        (h) =>
          h.pluginId === pluginId &&
          h.itemId === itemUrl &&
          (h.episodeKey ?? "") === selectedEpisode.url
      ) ?? null
    );
  }, [history, itemUrl, pluginId, selectedEpisode]);

  const resumeSecs =
    selectedEpHistory && !selectedEpHistory.completed && selectedEpHistory.positionSecs >= 10
      ? selectedEpHistory.positionSecs
      : undefined;

  const displayTitle = detail?.name || itemTitle;
  const displayPoster = detail?.posterUrl || itemPoster || enriched?.backdropUrl;

  const handleMarkEpisodeWatched = async (ep: ExtEpisode, idx: number) => {
    try {
      const epNum = parseEpNumber(ep.name, idx);
      const synced = await markEpisodeWatched({
        pluginId,
        itemId: itemUrl,
        episodeKey: ep.url,
        title: displayTitle,
        episodeTitle: ep.name,
        category: "anime",
        seasonNumber: 1,
        episodeNumber: epNum,
        posterUrl: displayPoster || undefined,
        externalIds: enriched?.imdbId ? { imdbId: enriched.imdbId } : undefined,
      });
      await refreshAll();
      pushToast(
        "success",
        `Marked ${ep.name} watched`,
        synced ? "Synced to Simkl" : "Saved locally"
      );
    } catch (err: unknown) {
      pushToast(
        "error",
        "Failed to mark watched",
        err instanceof Error ? err.message : String(err)
      );
    }
  };

  const handlePlay = async (source: ExtVideoSource) => {
    const mappedSources: StreamSource[] = videos.map((v) => ({
      label: v.quality || "Stream",
      url: v.url,
      streamType: inferStreamType(v.url),
      quality: inferQualityBadge(v.quality),
      headers: Object.keys(v.headers).length > 0 ? v.headers : undefined,
      subtitles: v.subtitles.map((s) => ({
        label: s.label,
        lang: s.lang || undefined,
        url: s.url,
      })),
    }));

    const mappedEpisodes = (detail?.episodes ?? []).map((ep, idx) => {
      const h = history.find(
        (entry) =>
          entry.pluginId === pluginId &&
          entry.itemId === itemUrl &&
          (entry.episodeKey ?? "") === ep.url
      );
      return {
        seasonNumber: 1,
        episodeNumber: parseEpNumber(ep.name, idx),
        episodeKey: ep.url,
        title: ep.name,
        sources: [],
        positionSecs: h?.positionSecs ?? 0,
        durationSecs: h?.durationSecs ?? 0,
        completed: h?.completed ?? false,
      };
    });

    const epIdx = selectedEpisode
      ? (detail?.episodes ?? []).findIndex((e) => e.url === selectedEpisode.url)
      : -1;
    const epNumber =
      selectedEpisode && epIdx >= 0 ? parseEpNumber(selectedEpisode.name, epIdx) : undefined;

    try {
      await playStreamRequest(
        {
          pluginId,
          pluginName: extension.name,
          itemId: itemUrl,
          title: displayTitle,
          episodeKey: selectedEpisode?.url,
          episodeTitle: selectedEpisode?.name,
          seasonNumber: epNumber ? 1 : undefined,
          episodeNumber: epNumber,
          category: "anime",
          streamUrl: source.url,
          streamType: inferStreamType(source.url),
          quality: inferQualityBadge(source.quality),
          posterUrl: detail?.posterUrl || itemPoster,
          resumeSecs,
          headers: Object.keys(source.headers).length > 0 ? source.headers : undefined,
          subtitles: source.subtitles.map((s) => ({
            label: s.label,
            lang: s.lang || undefined,
            url: s.url,
          })),
          externalIds: enriched?.imdbId ? { imdbId: enriched.imdbId } : {},
        },
        {
          sources: mappedSources,
          episodes: mappedEpisodes,
        }
      );
    } catch (err: unknown) {
      pushToast("error", "Playback failed", err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="space-y-5">
      <button
        type="button"
        onClick={onBack}
        className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] hover:border-[#3f3f46] hover:bg-[#1f1f23]"
      >
        <ArrowLeft className="h-3.5 w-3.5" />
        <span>{backLabel}</span>
      </button>

      <div className="flex flex-col gap-5 rounded-2xl border border-[#27272a] bg-[#111114] p-5 sm:flex-row">
        <div className="aspect-[2/3] w-36 shrink-0 overflow-hidden rounded-xl border border-white/15 bg-[#18181b] sm:w-44">
          {displayPoster ? (
            <img
              src={displayPoster}
              alt={displayTitle}
              className="h-full w-full object-cover"
            />
          ) : (
            <div className="flex h-full w-full items-center justify-center text-[#52525b]">
              <Tv className="h-8 w-8" />
            </div>
          )}
        </div>

        <div className="min-w-0 flex-1 space-y-3">
          <div>
            <h2 className="text-[22px] font-bold text-[#fafafa]">{displayTitle}</h2>
            <div className="mt-1 flex flex-wrap items-center gap-2 text-[12px] text-[#a1a1aa]">
              <span>
                {extension.name} · {extension.lang.toUpperCase()} · v{extension.version}
              </span>
              {enriched?.year && <span className="tabular-nums">· {enriched.year}</span>}
              {enriched?.rating && (
                <span className="inline-flex items-center gap-1 font-semibold text-amber-300 tabular-nums">
                  · <Star className="h-3.5 w-3.5 fill-current" />
                  {enriched.rating}
                </span>
              )}
              {enriched?.imdbId && (
                <span className="rounded border border-emerald-500/30 bg-emerald-500/10 px-1.5 py-0.5 font-mono text-[10px] text-emerald-300">
                  Simkl ID Linked
                </span>
              )}
            </div>
          </div>

          {detail?.genres && detail.genres.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {detail.genres.map((g) => (
                <span
                  key={g}
                  className="rounded-md border border-[#27272a] bg-[#18181b] px-2 py-0.5 text-[11px] text-[#d4d4d8]"
                >
                  {g}
                </span>
              ))}
            </div>
          )}

          {loadingDetail && (
            <div className="flex items-center gap-2 text-[13px] text-[#a1a1aa]">
              <Loader2 className="h-4 w-4 animate-spin text-indigo-400" />
              <span>Loading details...</span>
            </div>
          )}

          {detailError && (
            <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-3 text-[12px] text-rose-300">
              {detailError}
            </div>
          )}

          {(detail?.description || enriched?.description) && (
            <p className="whitespace-pre-line text-[13px] leading-relaxed text-[#d4d4d8]">
              {detail?.description || enriched?.description}
            </p>
          )}

          <div className="flex flex-wrap items-center gap-2.5 pt-1">
            {videos.length > 0 && videos[0] && (
              <button
                type="button"
                onClick={() => void handlePlay(videos[0]!)}
                className="inline-flex h-10 items-center gap-2 rounded-lg bg-[#6366f1] px-4 text-[13px] font-semibold text-white hover:bg-[#4f46e5]"
              >
                <Play className="h-4 w-4 fill-current" />
                <span>
                  {resumeSecs ? `Resume (${formatSeconds(resumeSecs)})` : "Play"}
                </span>
              </button>
            )}
            <PlaylistPickerButton
              providerId={pluginId}
              mediaId={itemUrl}
              title={displayTitle}
              posterUrl={detail?.posterUrl || itemPoster || null}
              mediaType="anime"
            />
          </div>
        </div>
      </div>

      {selectedEpisode && (
        <div className="space-y-2.5 rounded-xl border border-[#27272a] bg-[#18181b] p-4">
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-[13px] font-semibold text-[#fafafa]">
              Streams · {selectedEpisode.name}
            </h3>
            {loadingVideos && <Loader2 className="h-4 w-4 animate-spin text-indigo-400" />}
          </div>

          {videoError && (
            <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-2.5 text-[12px] text-rose-300">
              {videoError}
            </div>
          )}

          {!loadingVideos && videos.length === 0 && !videoError && (
            <p className="text-[12px] text-[#71717a]">No streams returned.</p>
          )}

          {videos.length > 0 && (
            <div className="space-y-2">
              {videos.map((src, idx) => {
                const headerCount = Object.keys(src.headers).length;
                return (
                  <div
                    key={`${src.url}-${idx}`}
                    className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[#27272a] bg-[#111114] p-3"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <Film className="h-3.5 w-3.5 shrink-0 text-indigo-400" />
                        <span className="text-[13px] font-medium text-[#fafafa]">
                          {src.quality}
                        </span>
                        <span className="rounded border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[#a1a1aa]">
                          {inferStreamType(src.url)}
                        </span>
                        {headerCount > 0 && (
                          <span className="rounded border border-indigo-500/35 bg-indigo-500/15 px-1.5 py-0.5 text-[10px] font-medium text-indigo-200">
                            {headerCount} custom header{headerCount === 1 ? "" : "s"}
                          </span>
                        )}
                      </div>
                      <p className="mt-1 truncate font-mono text-[11px] text-[#71717a]">
                        {src.url}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handlePlay(src)}
                      className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
                    >
                      <Play className="h-3.5 w-3.5 fill-current" />
                      <span>Play</span>
                    </button>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}

      {detail && detail.episodes.length > 0 && (
        <div className="space-y-2">
          <h3 className="text-[12px] font-semibold uppercase tracking-wider text-[#71717a]">
            Episodes ({detail.episodes.length})
          </h3>
          <div className="space-y-1.5">
            {detail.episodes.map((ep, idx) => {
              const active = selectedEpisode?.url === ep.url;
              const h = history.find(
                (entry) =>
                  entry.pluginId === pluginId &&
                  entry.itemId === itemUrl &&
                  (entry.episodeKey ?? "") === ep.url
              );
              const pct =
                h && h.durationSecs > 0 ? formatProgressPct(h.positionSecs, h.durationSecs) : 0;
              return (
                <div
                  key={ep.url}
                  className={`flex items-center gap-2 rounded-lg border px-3 py-2 transition-colors ${
                    active
                      ? "border-indigo-500/50 bg-indigo-500/12 text-[#fafafa]"
                      : "border-[#27272a] bg-[#18181b] text-[#d4d4d8] hover:border-[#3f3f46] hover:text-[#fafafa]"
                  }`}
                >
                  <button
                    type="button"
                    onClick={() => handleSelectEpisode(ep)}
                    className="min-w-0 flex-1 space-y-1 text-left"
                  >
                    <div className="flex items-center gap-2">
                      <span className="truncate text-[13px] font-medium">{ep.name}</span>
                      {h?.completed && (
                        <span className="rounded bg-emerald-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-300">
                          Watched
                        </span>
                      )}
                      {!h?.completed && h && h.positionSecs >= 10 && (
                        <span className="text-[11px] text-indigo-300 tabular-nums">
                          {formatSeconds(h.positionSecs)}
                        </span>
                      )}
                    </div>
                    {pct > 0 && !h?.completed && (
                      <div className="h-1 w-full max-w-xs overflow-hidden rounded-full bg-[#27272a]">
                        <div className="h-full bg-[#6366f1]" style={{ width: `${pct}%` }} />
                      </div>
                    )}
                  </button>

                  <button
                    type="button"
                    onClick={() => void handleMarkEpisodeWatched(ep, idx)}
                    title={h?.completed ? "Watched" : "Mark as watched"}
                    aria-label={`Mark ${ep.name} watched`}
                    className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-md border transition-colors ${
                      h?.completed
                        ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-300"
                        : "border-[#27272a] bg-[#111114] text-[#71717a] hover:border-emerald-500/40 hover:text-emerald-300"
                    }`}
                  >
                    <Check className="h-3.5 w-3.5" />
                  </button>

                  <button
                    type="button"
                    onClick={() => handleSelectEpisode(ep)}
                    aria-label={`Load ${ep.name}`}
                    className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md bg-indigo-500/15 text-indigo-300 hover:bg-indigo-500/25"
                  >
                    <Play className="h-3.5 w-3.5 fill-current" />
                  </button>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
