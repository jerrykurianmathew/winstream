import { Languages, Loader2 } from "lucide-react";
import { UNTAGGED_LANGUAGE_FILTER } from "../lib/languages";
import { useAppActivity, useAppStore } from "../store/useAppStore";

/**
 * Displays a compact action bar when filtering by a specific language while
 * some catalog titles still lack language metadata, letting the user include
 * untagged titles or trigger a metadata scan.
 */
export function LanguageFilterBanner() {
  const {
    languageFilter,
    untaggedLanguageCount,
    includeUntaggedInLanguageFilter,
    setIncludeUntaggedInLanguageFilter,
    detectCatalogLanguages,
  } = useAppStore();
  const { languageScanProgress } = useAppActivity();

  if (
    languageFilter === "all" ||
    languageFilter === UNTAGGED_LANGUAGE_FILTER ||
    untaggedLanguageCount === 0
  ) {
    return null;
  }

  const isScanning = languageScanProgress !== null;
  const scanLabel = languageScanProgress
    ? languageScanProgress.total > 0
      ? `Scanning ${languageScanProgress.scanned}/${languageScanProgress.total}...`
      : "Scanning..."
    : "Detect Languages";

  return (
    <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[#27272a] bg-[#18181b] px-4 py-2.5">
      <div className="flex min-w-0 items-center gap-2 text-[12px] text-[#a1a1aa]">
        <Languages className="h-4 w-4 shrink-0 text-indigo-400" />
        <span>
          <span className="font-medium text-[#fafafa] tabular-nums">
            {untaggedLanguageCount}
          </span>{" "}
          titles don&apos;t have language metadata yet.
        </span>
      </div>

      <div className="flex shrink-0 items-center gap-2">
        <button
          type="button"
          onClick={() => setIncludeUntaggedInLanguageFilter(!includeUntaggedInLanguageFilter)}
          className={`inline-flex h-8 items-center rounded-lg border px-3 text-[12px] font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
            includeUntaggedInLanguageFilter
              ? "border-indigo-500/45 bg-indigo-500/15 text-indigo-200 hover:bg-indigo-500/20"
              : "border-[#27272a] bg-[#111114] text-[#fafafa] hover:bg-[#1f1f23]"
          }`}
        >
          {includeUntaggedInLanguageFilter ? "Hide untagged" : "Include untagged"}
        </button>

        <button
          type="button"
          disabled={isScanning}
          onClick={() => void detectCatalogLanguages()}
          className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[12px] font-semibold text-white transition-colors hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400 disabled:opacity-60"
        >
          {isScanning && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
          <span>{scanLabel}</span>
        </button>
      </div>
    </div>
  );
}
