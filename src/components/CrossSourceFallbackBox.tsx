import { ExternalLink, Film, Loader2, Play, Search, Sparkles } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { resolveCs3StreamsForTitle } from "../lib/cloudstreamAndroid";
import { sortStreamSourcesByPreferredQuality } from "../lib/features";
import { isAndroidPlatform } from "../lib/platform";
import { resolveCrossSourceStreams } from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type { MediaCategory, StreamSource } from "../types/media";

interface CrossSourceFallbackBoxProps {
  excludePluginId: string;
  title: string;
  year?: number;
  category: MediaCategory;
  imdbId?: string;
  season?: number;
  episode?: number;
  highlightReason?: "empty" | "preview" | null;
  resetKey: string;
  onPlaySource: (
    source: StreamSource,
    allSources: StreamSource[],
    forceExternal?: boolean
  ) => Promise<void> | void;
  onSearchOtherSources: () => void;
}

export function CrossSourceFallbackBox({
  excludePluginId,
  title,
  year,
  category,
  imdbId,
  season,
  episode,
  highlightReason = null,
  resetKey,
  onPlaySource,
  onSearchOtherSources,
}: CrossSourceFallbackBoxProps) {
  const { settings } = useAppStore();
  const [loading, setLoading] = useState(false);
  const [checked, setChecked] = useState(false);
  const [sources, setSources] = useState<StreamSource[]>([]);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [launchingUrl, setLaunchingUrl] = useState<string | null>(null);
  const reqSeqRef = useRef(0);

  useEffect(() => {
    reqSeqRef.current += 1;
    setLoading(false);
    setChecked(false);
    setSources([]);
    setErrorMsg(null);
    setLaunchingUrl(null);
  }, [resetKey]);

  const handleFindAlternatives = async () => {
    const seq = ++reqSeqRef.current;
    setLoading(true);
    setErrorMsg(null);
    try {
      const [rustRes, cs3Res] = await Promise.allSettled([
        resolveCrossSourceStreams({
          excludePluginId,
          title,
          year,
          category,
          imdbId,
          season,
          episode,
        }),
        resolveCs3StreamsForTitle({
          excludePluginId,
          title,
          year,
          category,
          season,
          episode,
        }),
      ]);
      if (reqSeqRef.current !== seq) return;
      const merged: StreamSource[] = [];
      const seenUrls = new Set<string>();
      const pushUnique = (list: StreamSource[]) => {
        for (const src of list) {
          if (!src.url || seenUrls.has(src.url)) continue;
          seenUrls.add(src.url);
          merged.push(src);
        }
      };
      if (cs3Res.status === "fulfilled") pushUnique(cs3Res.value);
      if (rustRes.status === "fulfilled") pushUnique(rustRes.value);
      const sorted = sortStreamSourcesByPreferredQuality(
        merged,
        settings.preferredQuality ?? "auto"
      );
      setSources(sorted);
      if (sorted.length === 0 && rustRes.status === "rejected" && cs3Res.status === "rejected") {
        setErrorMsg(
          rustRes.reason instanceof Error ? rustRes.reason.message : String(rustRes.reason)
        );
      }
      setChecked(true);
    } catch (err: unknown) {
      if (reqSeqRef.current !== seq) return;
      setErrorMsg(err instanceof Error ? err.message : String(err));
      setChecked(true);
    } finally {
      if (reqSeqRef.current === seq) {
        setLoading(false);
      }
    }
  };

  const handlePlay = async (source: StreamSource, forceExternal = false) => {
    setLaunchingUrl(source.url);
    try {
      await onPlaySource(source, sources, forceExternal);
    } finally {
      setLaunchingUrl((cur) => (cur === source.url ? null : cur));
    }
  };

  const isAndroid = isAndroidPlatform();
  const isHighlighted = highlightReason === "empty" || highlightReason === "preview";

  return (
    <section
      aria-label="Alternative stream sources"
      className={`space-y-3 rounded-xl border p-4 ${
        isHighlighted
          ? "border-amber-500/35 bg-amber-500/[0.06]"
          : "border-[#27272a] bg-[#18181b]/70"
      }`}
    >
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div className="min-w-0 flex-1 space-y-0.5">
          <div className="flex items-center gap-2">
            <Sparkles
              className={`h-4 w-4 shrink-0 ${
                isHighlighted ? "text-amber-300" : "text-indigo-400"
              }`}
            />
            <h3 className="text-[13px] font-semibold text-[#fafafa]">
              Alternative Streams
            </h3>
            {checked && (
              <span className="rounded-md border border-[#27272a] bg-[#111114] px-1.5 py-0.5 text-[11px] font-semibold text-[#a1a1aa] tabular-nums">
                {sources.length}
              </span>
            )}
          </div>
          <p className="text-[12px] text-[#a1a1aa]">
            {highlightReason === "preview"
              ? "Only preview clips were returned — check other installed providers, Stremio addons, and extensions."
              : highlightReason === "empty"
                ? "No playable streams from this source — check other installed providers & addons."
                : "Need another mirror or language? Resolve streams from your other installed providers and addons."}
          </p>
        </div>

        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={loading}
            onClick={() => void handleFindAlternatives()}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white transition-colors hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400 disabled:opacity-60"
          >
            {loading ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Sparkles className="h-3.5 w-3.5" />
            )}
            <span>
              {loading
                ? "Checking..."
                : checked
                  ? "Refresh Alternatives"
                  : "Find Alternative Streams"}
            </span>
          </button>
        </div>
      </div>

      {errorMsg && (
        <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-2.5 text-[12px] text-rose-300">
          {errorMsg}
        </div>
      )}

      {checked && !loading && sources.length === 0 && !errorMsg && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[#27272a] bg-[#111114] px-3.5 py-2.5 text-[12px] text-[#a1a1aa]">
          <span>No alternative streams were found automatically for this title.</span>
          <button
            type="button"
            onClick={onSearchOtherSources}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#3f3f46] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-indigo-500/50 hover:bg-[#1f1f23]"
          >
            <Search className="h-3.5 w-3.5 text-indigo-300" />
            <span>Search All Sources</span>
          </button>
        </div>
      )}

      {sources.length > 0 && (
        <div className="space-y-2">
          {sources.map((src, idx) => {
            const isLaunching = launchingUrl === src.url;
            return (
              <div
                key={`${src.url}-${idx}`}
                className="flex flex-col gap-3 rounded-lg border border-[#27272a] bg-[#111114] p-3 sm:flex-row sm:items-center sm:justify-between"
              >
                <div className="min-w-0 flex-1 space-y-1.5">
                  <div className="flex items-start gap-2">
                    <Film className="mt-0.5 h-3.5 w-3.5 shrink-0 text-indigo-400" />
                    <span className="min-w-0 break-words text-[13px] leading-snug font-medium text-[#fafafa]">
                      {src.label}
                    </span>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="shrink-0 rounded border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 font-mono text-[10px] font-semibold text-indigo-200">
                      {src.quality}
                    </span>
                    <span className="shrink-0 rounded border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[#a1a1aa]">
                      {src.streamType}
                    </span>
                  </div>
                </div>

                <div className="flex items-center gap-2 sm:shrink-0">
                  <button
                    type="button"
                    disabled={isLaunching}
                    onClick={() => void handlePlay(src, false)}
                    className="inline-flex h-9 min-h-[38px] flex-1 items-center justify-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white transition-colors hover:bg-[#4f46e5] disabled:opacity-60 sm:flex-none"
                  >
                    {isLaunching ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Play className="h-3.5 w-3.5 fill-current" />
                    )}
                    <span>Play</span>
                  </button>
                  <button
                    type="button"
                    disabled={isLaunching}
                    onClick={() => void handlePlay(src, true)}
                    title={
                      isAndroid
                        ? "Open in external Android player"
                        : "Open directly in external mpv window"
                    }
                    className="inline-flex h-9 min-h-[38px] items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3 text-[12px] font-medium text-[#fafafa] transition-colors hover:border-[#3f3f46] hover:bg-[#1f1f23] disabled:opacity-60"
                  >
                    <ExternalLink className="h-3.5 w-3.5 text-[#a1a1aa]" />
                    <span>{isAndroid ? "External Player" : "Open in mpv"}</span>
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}
