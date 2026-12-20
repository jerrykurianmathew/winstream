import { FolderGit2, Plus, RefreshCw, RotateCcw, Trash2 } from "lucide-react";
import { useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { formatRelativeTime } from "../lib/format";
import { useAppStore } from "../store/useAppStore";

export function PluginsView() {
  const {
    repositories,
    setAddRepoModalOpen,
    toggleRepository,
    refreshRepository,
    removeRepository,
    restoreDemo,
  } = useAppStore();

  const [refreshingId, setRefreshingId] = useState<string | null>(null);
  const hasDemo = repositories.some((r) => r.id === "winstream-demo");

  const handleRefresh = async (repoId: string) => {
    setRefreshingId(repoId);
    try {
      await refreshRepository(repoId);
    } finally {
      setRefreshingId(null);
    }
  };

  return (
    <section aria-labelledby="plugins-heading" className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 id="plugins-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Plugins & Repositories
          </h1>
          <p className="mt-0.5 text-[12px] text-[#a1a1aa]">
            Manage JSON catalog sources (remote HTTPS manifests or local imports)
          </p>
        </div>

        <div className="flex items-center gap-2.5">
          {!hasDemo && (
            <button
              type="button"
              onClick={() => void restoreDemo()}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              <span>Restore Demo Streams</span>
            </button>
          )}
          <button
            type="button"
            onClick={() => setAddRepoModalOpen(true)}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            <Plus className="h-4 w-4" />
            <span>Add Repository</span>
          </button>
        </div>
      </div>

      {repositories.length === 0 ? (
        <EmptyState
          icon={FolderGit2}
          title="No repositories installed"
          description="Add a WinStream JSON repository URL, import a local manifest, or restore the built-in demo streams."
          actionLabel="Add Repository"
          onAction={() => setAddRepoModalOpen(true)}
          secondaryLabel="Restore Demo Streams"
          onSecondary={() => void restoreDemo()}
        />
      ) : (
        <div className="space-y-3">
          {repositories.map((repo) => {
            const isRefreshing = refreshingId === repo.id;
            return (
              <div
                key={repo.id}
                className="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-[#27272a] bg-[#18181b] p-4"
              >
                <div className="min-w-0 flex-1 space-y-1.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-[14px] font-semibold text-[#fafafa]">{repo.name}</h2>
                    <span className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[11px] text-[#a1a1aa]">
                      {repo.id}
                    </span>
                    <span className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 text-[11px] capitalize text-[#71717a]">
                      {repo.sourceType}
                    </span>
                  </div>

                  {repo.description && (
                    <p className="text-[12px] text-[#a1a1aa]">{repo.description}</p>
                  )}

                  <div className="flex flex-wrap items-center gap-2 text-[12px] text-[#71717a] tabular-nums">
                    <span className="text-[#a1a1aa]">{repo.itemCount} items</span>
                    {repo.lastSyncedAt && (
                      <>
                        <span>·</span>
                        <span>Synced {formatRelativeTime(repo.lastSyncedAt)}</span>
                      </>
                    )}
                    {repo.sourceUrl && (
                      <>
                        <span>·</span>
                        <span className="max-w-md truncate font-mono text-[11px]">
                          {repo.sourceUrl}
                        </span>
                      </>
                    )}
                  </div>
                </div>

                <div className="flex shrink-0 items-center gap-2.5">
                  {repo.sourceUrl && (
                    <button
                      type="button"
                      disabled={isRefreshing}
                      onClick={() => void handleRefresh(repo.id)}
                      title="Refresh remote manifest"
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-2.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-60"
                    >
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${isRefreshing ? "animate-spin text-indigo-400" : ""}`}
                      />
                      <span>Refresh</span>
                    </button>
                  )}

                  <button
                    type="button"
                    role="switch"
                    aria-checked={repo.enabled}
                    aria-label={`Toggle ${repo.name}`}
                    onClick={() => void toggleRepository(repo.id, !repo.enabled)}
                    className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
                      repo.enabled
                        ? "border-indigo-500 bg-[#6366f1]"
                        : "border-[#3f3f46] bg-[#27272a]"
                    }`}
                  >
                    <span
                      className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform duration-150 ${
                        repo.enabled ? "translate-x-5" : "translate-x-1"
                      }`}
                    />
                  </button>

                  <button
                    type="button"
                    onClick={() => void removeRepository(repo.id)}
                    aria-label={`Remove ${repo.name}`}
                    title="Remove repository"
                    className="flex h-8 w-8 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#71717a] hover:border-red-500/40 hover:text-red-400"
                  >
                    <Trash2 className="h-4 w-4" />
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
