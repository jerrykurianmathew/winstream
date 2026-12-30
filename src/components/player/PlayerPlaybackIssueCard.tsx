import { ExternalLink, Search } from "lucide-react";
import type { StreamSource } from "../../types/media";

interface PlayerPlaybackIssueCardProps {
  errorMsg: string;
  sources: StreamSource[];
  currentStreamUrl: string;
  failedSourceUrls: Set<string>;
  nextUntriedSource: StreamSource | null;
  searchingMoreSources?: boolean;
  showOpenInMpv?: boolean;
  onSelectSource: (src: StreamSource) => void;
  onFindMoreSources: () => void;
  onRetry: () => void;
  onOpenInMpv?: () => void;
}

export function PlayerPlaybackIssueCard({
  errorMsg,
  sources,
  currentStreamUrl,
  failedSourceUrls,
  nextUntriedSource,
  searchingMoreSources = false,
  showOpenInMpv = false,
  onSelectSource,
  onFindMoreSources,
  onRetry,
  onOpenInMpv,
}: PlayerPlaybackIssueCardProps) {
  return (
    <div
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      className="pointer-events-auto mx-4 w-full max-w-lg rounded-xl border border-[#27272a] bg-[#18181b]/95 p-6 text-center shadow-2xl backdrop-blur-md"
    >
      <h3 className="text-[15px] font-semibold text-[#fafafa]">Playback Issue</h3>
      <p className="mt-2 break-words [overflow-wrap:anywhere] text-[13px] leading-relaxed text-[#a1a1aa]">
        {errorMsg}
      </p>
      {failedSourceUrls.size > 1 && sources.length > 1 && (
        <p className="mt-1.5 text-[11px] text-[#71717a] tabular-nums">
          Tried {Math.min(failedSourceUrls.size, sources.length)} of {sources.length} sources.
        </p>
      )}
      <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
        {nextUntriedSource ? (
          <>
            <button
              type="button"
              onClick={() => onSelectSource(nextUntriedSource)}
              className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
            >
              Try Next Source
            </button>
            <button
              type="button"
              disabled={searchingMoreSources}
              onClick={onFindMoreSources}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-indigo-500/40 bg-indigo-500/15 px-3.5 text-[12px] font-medium text-indigo-200 hover:bg-indigo-500/25 disabled:opacity-60"
            >
              <Search className="h-3.5 w-3.5" />
              <span>{searchingMoreSources ? "Searching..." : "Find More Sources"}</span>
            </button>
          </>
        ) : (
          <button
            type="button"
            disabled={searchingMoreSources}
            onClick={onFindMoreSources}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
          >
            <Search className="h-3.5 w-3.5" />
            <span>{searchingMoreSources ? "Searching..." : "Find More Sources"}</span>
          </button>
        )}
        <button
          type="button"
          onClick={onRetry}
          className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
        >
          Retry Stream
        </button>
        {showOpenInMpv && onOpenInMpv && (
          <button
            type="button"
            onClick={onOpenInMpv}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
          >
            <ExternalLink className="h-3.5 w-3.5" />
            <span>Open in mpv</span>
          </button>
        )}
      </div>
      {sources.length > 1 && (
        <div className="mt-5 border-t border-[#27272a] pt-4 text-left">
          <p className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-[#71717a]">
            Switch Source
          </p>
          <div className="max-h-40 space-y-1 overflow-y-auto pr-1">
            {sources.map((src, idx) => {
              const isCurrent = src.url === currentStreamUrl;
              const isFailed = failedSourceUrls.has(src.url);
              return (
                <button
                  key={`${src.label}-${idx}`}
                  type="button"
                  disabled={isCurrent}
                  onClick={() => onSelectSource(src)}
                  className={`flex w-full items-center justify-between gap-2 rounded-lg border px-2.5 py-2 text-left text-[12px] transition-colors ${
                    isCurrent
                      ? "border-indigo-500/40 bg-indigo-500/10 text-indigo-200"
                      : "border-[#27272a] bg-[#111114] text-[#fafafa] hover:bg-[#27272a]"
                  }`}
                >
                  <span className="min-w-0 truncate">{src.label}</span>
                  <span className="flex shrink-0 items-center gap-1.5">
                    <span className="rounded bg-[#27272a] px-1.5 py-0.5 font-mono text-[10px] text-[#d4d4d8]">
                      {src.quality}
                    </span>
                    {isCurrent ? (
                      <span className="rounded bg-indigo-500/20 px-1.5 py-0.5 text-[10px] font-medium text-indigo-300">
                        Current
                      </span>
                    ) : isFailed ? (
                      <span className="rounded bg-red-500/15 px-1.5 py-0.5 text-[10px] font-medium text-red-300">
                        Failed
                      </span>
                    ) : null}
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
