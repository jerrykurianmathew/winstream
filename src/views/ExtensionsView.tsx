import {
  Download,
  Loader2,
  Plus,
  Power,
  Puzzle,
  RefreshCw,
  RotateCcw,
  Search,
  Settings2,
  Trash2,
  Wifi,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { useAppStore } from "../store/useAppStore";
import {
  extAddRepo,
  extFetchCatalog,
  extGetNetworkOverrides,
  extGetPreferences,
  extInstall,
  extListInstalled,
  extListRepos,
  extRemoveRepo,
  extRollback,
  extSetNetworkOverrides,
  extSetPreference,
  extTestRepo,
  extToggleEnabled,
  extUninstall,
  notifyExtensionsUpdated,
  type ExtCatalogEntry,
  type ExtInstalledEntry,
  type ExtPrefEntry,
  type ExtRepo,
} from "../types/extensions";

function ExtensionIcon({ src }: { src: string }) {
  const [failed, setFailed] = useState(false);
  if (!src || failed) {
    return <Puzzle className="h-5 w-5 text-[#71717a]" />;
  }
  return (
    <img
      src={src}
      alt=""
      loading="lazy"
      decoding="async"
      onError={() => setFailed(true)}
      className="h-full w-full object-cover"
    />
  );
}

const SAMPLE_REPO_URL =
  "https://raw.githubusercontent.com/Mallyd11/mangayomi-anime-extensions/main/anime_index.json";

export function ExtensionsView() {
  const { setActiveView, pushToast } = useAppStore();

  const [tab, setTab] = useState<"installed" | "available">("installed");
  const [repos, setRepos] = useState<ExtRepo[]>([]);
  const [installed, setInstalled] = useState<ExtInstalledEntry[]>([]);
  const [catalog, setCatalog] = useState<ExtCatalogEntry[]>([]);
  const [repoInput, setRepoInput] = useState("");
  const [hideNsfw, setHideNsfw] = useState(true);
  const [addingRepo, setAddingRepo] = useState(false);
  const [loadingCatalog, setLoadingCatalog] = useState(false);
  const [updatingAll, setUpdatingAll] = useState(false);
  const [busyExtId, setBusyExtId] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [prefsTarget, setPrefsTarget] = useState<ExtInstalledEntry | null>(null);
  const [prefsItems, setPrefsItems] = useState<ExtPrefEntry[]>([]);
  const [prefsLoading, setPrefsLoading] = useState(false);
  const [prefsError, setPrefsError] = useState<string | null>(null);
  const [netCookie, setNetCookie] = useState("");
  const [netUserAgent, setNetUserAgent] = useState("");
  const [savingNet, setSavingNet] = useState(false);
  const [testingRepoUrl, setTestingRepoUrl] = useState<string | null>(null);
  const [repoTestBadge, setRepoTestBadge] = useState<Record<string, { ok: boolean; label: string }>>({});

  const loadLocal = useCallback(async () => {
    try {
      const [repoList, instList] = await Promise.all([extListRepos(), extListInstalled()]);
      setRepos(repoList);
      setInstalled(instList);
      return { repoList, instList };
    } catch (err: unknown) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
      return { repoList: [], instList: [] };
    }
  }, []);

  const refreshCatalog = useCallback(async () => {
    setLoadingCatalog(true);
    setErrorMsg(null);
    try {
      const items = await extFetchCatalog();
      setCatalog(items);
    } catch (err: unknown) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setLoadingCatalog(false);
    }
  }, []);

  useEffect(() => {
    void loadLocal().then(({ repoList }) => {
      if (repoList.length > 0) {
        void refreshCatalog();
      }
    });
  }, [loadLocal, refreshCatalog]);

  const updatableEntries = useMemo(
    () => catalog.filter((entry) => entry.installed && entry.updateAvailable),
    [catalog]
  );

  const visibleCatalog = useMemo(
    () => (hideNsfw ? catalog.filter((entry) => !entry.isNsfw) : catalog),
    [catalog, hideNsfw]
  );

  const handleAddRepo = async (e: React.FormEvent) => {
    e.preventDefault();
    const url = repoInput.trim();
    if (!url) return;
    setAddingRepo(true);
    setErrorMsg(null);
    try {
      const added = await extAddRepo(url);
      setRepoInput("");
      await loadLocal();
      await refreshCatalog();
      setTab("available");
      notifyExtensionsUpdated();
      pushToast("success", "Added extension repo", added.name);
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      pushToast("error", "Failed to add repo", msg);
    } finally {
      setAddingRepo(false);
    }
  };

  const handleRemoveRepo = async (url: string) => {
    setErrorMsg(null);
    try {
      await extRemoveRepo(url);
      await loadLocal();
      setCatalog((prev) => prev.filter((item) => item.repoUrl !== url));
      notifyExtensionsUpdated();
      pushToast("info", "Removed extension repository");
    } catch (err: unknown) {
      pushToast("error", "Remove failed", err instanceof Error ? err.message : String(err));
    }
  };

  const handleInstall = async (extensionId: string, name: string, isUpdate = false) => {
    setBusyExtId(extensionId);
    setErrorMsg(null);
    try {
      await extInstall(extensionId);
      await loadLocal();
      setCatalog((prev) =>
        prev.map((item) =>
          item.id === extensionId
            ? {
                ...item,
                installed: true,
                installedVersion: item.version,
                updateAvailable: false,
              }
            : item
        )
      );
      notifyExtensionsUpdated();
      pushToast("success", isUpdate ? `Updated ${name}` : `Installed ${name}`);
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      pushToast("error", `Failed to install ${name}`, msg);
    } finally {
      setBusyExtId(null);
    }
  };

  const handleUpdateAll = async () => {
    if (updatableEntries.length === 0 || updatingAll) return;
    setUpdatingAll(true);
    let okCount = 0;
    for (const entry of updatableEntries) {
      try {
        await extInstall(entry.id);
        okCount += 1;
      } catch {
        // Continue remaining updates
      }
    }
    await loadLocal();
    await refreshCatalog();
    notifyExtensionsUpdated();
    setUpdatingAll(false);
    pushToast("success", `Updated ${okCount}/${updatableEntries.length} extension(s)`);
  };

  const handleUninstall = async (extensionId: string, name: string) => {
    setBusyExtId(extensionId);
    setErrorMsg(null);
    try {
      await extUninstall(extensionId);
      await loadLocal();
      setCatalog((prev) =>
        prev.map((item) =>
          item.id === extensionId
            ? { ...item, installed: false, installedVersion: null, updateAvailable: false }
            : item
        )
      );
      notifyExtensionsUpdated();
      pushToast("info", `Uninstalled ${name}`);
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      pushToast("error", `Failed to uninstall ${name}`, msg);
    } finally {
      setBusyExtId(null);
    }
  };

  const handleTestRepo = async (url: string) => {
    setTestingRepoUrl(url);
    try {
      const res = await extTestRepo(url);
      setRepoTestBadge((prev) => ({
        ...prev,
        [url]: {
          ok: res.ok,
          label: res.ok ? `OK · ${res.extensionCount} ext · ${res.latencyMs}ms` : res.message,
        },
      }));
      pushToast(res.ok ? "success" : "error", res.ok ? "Repo reachable" : "Repo check failed", res.message);
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setRepoTestBadge((prev) => ({ ...prev, [url]: { ok: false, label: msg } }));
    } finally {
      setTestingRepoUrl(null);
    }
  };

  const handleToggleEnabled = async (ext: ExtInstalledEntry) => {
    const nextEnabled = ext.enabled === false;
    setBusyExtId(ext.id);
    try {
      await extToggleEnabled(ext.id, nextEnabled);
      await loadLocal();
      notifyExtensionsUpdated();
      pushToast("info", nextEnabled ? `Enabled ${ext.name}` : `Disabled ${ext.name}`);
    } catch (err: unknown) {
      pushToast("error", "Toggle failed", err instanceof Error ? err.message : String(err));
    } finally {
      setBusyExtId(null);
    }
  };

  const handleRollback = async (ext: ExtInstalledEntry) => {
    setBusyExtId(ext.id);
    try {
      await extRollback(ext.id);
      await loadLocal();
      notifyExtensionsUpdated();
      pushToast("success", `Rolled back ${ext.name}`, "Previous script backup restored.");
    } catch (err: unknown) {
      pushToast("error", "Rollback failed", err instanceof Error ? err.message : String(err));
    } finally {
      setBusyExtId(null);
    }
  };

  const handleOpenPrefs = async (ext: ExtInstalledEntry) => {
    setPrefsTarget(ext);
    setPrefsItems([]);
    setPrefsError(null);
    setNetCookie("");
    setNetUserAgent("");
    setPrefsLoading(true);
    try {
      const [items, overrides] = await Promise.all([
        extGetPreferences(ext.id).catch((err: unknown) => {
          setPrefsError(err instanceof Error ? err.message : String(err));
          return [] as ExtPrefEntry[];
        }),
        extGetNetworkOverrides(ext.id).catch(() => ({ cookie: "", userAgent: "" })),
      ]);
      setPrefsItems(items);
      setNetCookie(overrides.cookie);
      setNetUserAgent(overrides.userAgent);
    } finally {
      setPrefsLoading(false);
    }
  };

  const handleSaveNetworkOverrides = async () => {
    if (!prefsTarget) return;
    setSavingNet(true);
    try {
      await extSetNetworkOverrides(
        prefsTarget.id,
        netCookie.trim() || null,
        netUserAgent.trim() || null
      );
      pushToast("success", "Saved network overrides", prefsTarget.name);
    } catch (err: unknown) {
      pushToast("error", "Failed to save overrides", err instanceof Error ? err.message : String(err));
    } finally {
      setSavingNet(false);
    }
  };

  const handleUpdatePref = async (
    key: string,
    nextVal: boolean | string | string[]
  ) => {
    if (!prefsTarget) return;
    setPrefsItems((prev) =>
      prev.map((item) => (item.key === key ? { ...item, value: nextVal } : item))
    );
    try {
      await extSetPreference(prefsTarget.id, key, nextVal);
    } catch (err: unknown) {
      pushToast(
        "error",
        "Failed to save preference",
        err instanceof Error ? err.message : String(err)
      );
    }
  };

  const handleBrowseExtension = (extensionId: string) => {
    window.sessionStorage.setItem("winstream.active_ext_id", extensionId);
    notifyExtensionsUpdated();
    setActiveView("search");
  };

  return (
    <section aria-labelledby="extensions-heading" className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 id="extensions-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Extensions
          </h1>
          <p className="mt-0.5 text-[12px] text-[#a1a1aa]">
            Mangayomi-compatible JavaScript repositories executed locally in a QuickJS sandbox
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {updatableEntries.length > 0 && (
            <button
              type="button"
              disabled={updatingAll}
              onClick={() => void handleUpdateAll()}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
            >
              {updatingAll ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Download className="h-3.5 w-3.5" />
              )}
              <span>Update All ({updatableEntries.length})</span>
            </button>
          )}
          <button
            type="button"
            disabled={loadingCatalog || repos.length === 0}
            onClick={() => void refreshCatalog()}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${loadingCatalog ? "animate-spin text-indigo-400" : ""}`}
            />
            <span>Refresh Catalog</span>
          </button>
        </div>
      </div>

      {/* Repositories section */}
      <div className="space-y-3 rounded-xl border border-[#27272a] bg-[#18181b] p-4">
        <h2 className="text-[13px] font-semibold text-[#fafafa]">Repositories</h2>
        <form onSubmit={(e) => void handleAddRepo(e)} className="flex flex-wrap gap-2">
          <input
            type="url"
            value={repoInput}
            onChange={(e) => setRepoInput(e.target.value)}
            placeholder={SAMPLE_REPO_URL}
            aria-label="Mangayomi anime_index.json repository URL"
            className="h-9 min-w-[240px] flex-1 rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
          />
          <button
            type="submit"
            disabled={addingRepo || !repoInput.trim()}
            className="inline-flex h-9 items-center gap-1.5 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
          >
            {addingRepo ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Plus className="h-3.5 w-3.5" />
            )}
            <span>Add Repo</span>
          </button>
        </form>

        {repos.length > 0 && (
          <div className="space-y-1.5 pt-1">
            {repos.map((repo) => {
              const badge = repoTestBadge[repo.url];
              return (
                <div
                  key={repo.url}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[#27272a] bg-[#111114] px-3 py-2"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <p className="truncate text-[12px] font-semibold text-[#fafafa]">{repo.name}</p>
                      {typeof repo.extensionCount === "number" && repo.extensionCount > 0 && (
                        <span className="rounded border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 text-[10px] text-[#a1a1aa] tabular-nums">
                          {repo.extensionCount} entries
                        </span>
                      )}
                      {repo.lastError && (
                        <span
                          title={repo.lastError}
                          className="rounded bg-rose-500/15 px-1.5 py-0.5 text-[10px] font-medium text-rose-300"
                        >
                          Error
                        </span>
                      )}
                      {badge && (
                        <span
                          className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                            badge.ok
                              ? "bg-emerald-500/15 text-emerald-300"
                              : "bg-rose-500/15 text-rose-300"
                          }`}
                        >
                          {badge.label}
                        </span>
                      )}
                    </div>
                    <p className="truncate font-mono text-[11px] text-[#71717a]">{repo.url}</p>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    <button
                      type="button"
                      disabled={testingRepoUrl === repo.url}
                      onClick={() => void handleTestRepo(repo.url)}
                      aria-label={`Test ${repo.name}`}
                      title="Test connection"
                      className="inline-flex h-7 items-center gap-1 rounded border border-[#27272a] bg-[#18181b] px-2 text-[11px] text-[#a1a1aa] hover:text-[#fafafa] disabled:opacity-50"
                    >
                      {testingRepoUrl === repo.url ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <Wifi className="h-3 w-3" />
                      )}
                      <span>Test</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleRemoveRepo(repo.url)}
                      aria-label={`Remove ${repo.name}`}
                      className="flex h-7 w-7 items-center justify-center rounded text-[#71717a] hover:bg-rose-500/15 hover:text-rose-400"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {errorMsg && (
        <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-3 text-[12px] text-rose-300">
          {errorMsg}
        </div>
      )}

      {/* Tabs + NSFW toggle */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[#27272a] pb-3">
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setTab("installed")}
            className={`h-8 rounded-lg px-3.5 text-[12px] font-medium transition-colors ${
              tab === "installed"
                ? "bg-[#6366f1] text-white"
                : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:text-[#fafafa]"
            }`}
          >
            Installed ({installed.length})
          </button>
          <button
            type="button"
            onClick={() => setTab("available")}
            className={`h-8 rounded-lg px-3.5 text-[12px] font-medium transition-colors ${
              tab === "available"
                ? "bg-[#6366f1] text-white"
                : "border border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:text-[#fafafa]"
            }`}
          >
            Available ({visibleCatalog.length})
          </button>
        </div>

        <label className="flex cursor-pointer items-center gap-2 text-[12px] text-[#a1a1aa]">
          <input
            type="checkbox"
            checked={hideNsfw}
            onChange={(e) => setHideNsfw(e.target.checked)}
            className="h-4 w-4 accent-indigo-500"
          />
          <span>Hide NSFW</span>
        </label>
      </div>

      {tab === "installed" ? (
        installed.length === 0 ? (
          <EmptyState
            icon={Puzzle}
            title="No extensions installed"
            description="Add a Mangayomi anime_index.json repository above, then install extensions from the Available tab."
            actionLabel={catalog.length > 0 ? "View Available" : "Use Sample Repo"}
            onAction={() => {
              if (catalog.length > 0) {
                setTab("available");
              } else {
                setRepoInput(SAMPLE_REPO_URL);
              }
            }}
          />
        ) : (
          <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
            {installed.map((ext) => {
              const catMatch = catalog.find((c) => c.id === ext.id);
              const busy = busyExtId === ext.id;
              return (
                <div
                  key={ext.id}
                  className={`card-auto flex flex-wrap items-center gap-3.5 rounded-xl border border-[#27272a] bg-[#18181b] p-3.5 ${
                    ext.enabled === false ? "opacity-60" : ""
                  }`}
                >
                  <div className="flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-lg border border-[#27272a] bg-[#111114]">
                    <ExtensionIcon src={ext.iconUrl} />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <h3 className="truncate text-[13px] font-semibold text-[#fafafa]">
                        {ext.name}
                      </h3>
                      <span className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[#a1a1aa]">
                        {ext.lang}
                      </span>
                      <span className="text-[11px] text-[#71717a] tabular-nums">
                        v{ext.version}
                      </span>
                      {ext.hasCloudflare && (
                        <span
                          title="May require Cloudflare bypass"
                          className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300"
                        >
                          CF
                        </span>
                      )}
                      {ext.isNsfw && (
                        <span className="rounded bg-rose-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-rose-300">
                          NSFW
                        </span>
                      )}
                    </div>
                    <p className="mt-0.5 truncate text-[11px] text-[#71717a]">{ext.baseUrl}</p>
                  </div>

                  <div className="flex shrink-0 items-center gap-1.5">
                    {catMatch?.updateAvailable && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleInstall(ext.id, ext.name, true)}
                        className="inline-flex h-8 items-center gap-1 rounded-lg border border-indigo-500/40 bg-indigo-500/15 px-2.5 text-[11px] font-medium text-indigo-200 hover:bg-indigo-500/25 disabled:opacity-50"
                      >
                        <Download className="h-3 w-3" />
                        <span>v{catMatch.version}</span>
                      </button>
                    )}
                    {ext.hasBackup && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleRollback(ext)}
                        aria-label={`Rollback ${ext.name}`}
                        title="Roll back to previous script backup"
                        className="flex h-8 w-8 items-center justify-center rounded-lg border border-amber-500/30 bg-amber-500/10 text-amber-300 hover:bg-amber-500/20 disabled:opacity-50"
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                      </button>
                    )}
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleToggleEnabled(ext)}
                      aria-label={ext.enabled === false ? `Enable ${ext.name}` : `Disable ${ext.name}`}
                      title={ext.enabled === false ? "Enable extension" : "Disable extension"}
                      className={`flex h-8 w-8 items-center justify-center rounded-lg border disabled:opacity-50 ${
                        ext.enabled === false
                          ? "border-[#27272a] bg-[#111114] text-[#71717a] hover:text-emerald-300"
                          : "border-emerald-500/30 bg-emerald-500/10 text-emerald-300 hover:bg-emerald-500/20"
                      }`}
                    >
                      <Power className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleOpenPrefs(ext)}
                      aria-label={`Settings for ${ext.name}`}
                      title="Extension preferences"
                      className="flex h-8 w-8 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
                    >
                      <Settings2 className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => handleBrowseExtension(ext.id)}
                      className="inline-flex h-8 items-center gap-1 rounded-lg bg-[#6366f1] px-2.5 text-[11px] font-semibold text-white hover:bg-[#4f46e5]"
                    >
                      <Search className="h-3 w-3" />
                      <span>Browse</span>
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleUninstall(ext.id, ext.name)}
                      aria-label={`Uninstall ${ext.name}`}
                      className="flex h-8 w-8 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#71717a] hover:border-rose-500/40 hover:text-rose-400 disabled:opacity-50"
                    >
                      {busy ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="h-3.5 w-3.5" />
                      )}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )
      ) : loadingCatalog && visibleCatalog.length === 0 ? (
        <div className="flex items-center gap-2 py-8 text-[13px] text-[#a1a1aa]">
          <Loader2 className="h-4 w-4 animate-spin text-indigo-400" />
          <span>Fetching extension repositories...</span>
        </div>
      ) : visibleCatalog.length === 0 ? (
        <EmptyState
          icon={Puzzle}
          title="No available extensions"
          description="Add a Mangayomi anime_index.json repository above and refresh, or disable Hide NSFW."
        />
      ) : (
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          {visibleCatalog.map((ext) => {
            const busy = busyExtId === ext.id;
            return (
              <div
                key={ext.id}
                className="card-auto flex items-center gap-3.5 rounded-xl border border-[#27272a] bg-[#18181b] p-3.5"
              >
                <div className="flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-lg border border-[#27272a] bg-[#111114]">
                  <ExtensionIcon src={ext.iconUrl} />
                </div>
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <h3 className="truncate text-[13px] font-semibold text-[#fafafa]">
                      {ext.name}
                    </h3>
                    <span className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[#a1a1aa]">
                      {ext.lang}
                    </span>
                    <span className="text-[11px] text-[#71717a] tabular-nums">
                      v{ext.version}
                    </span>
                    {ext.hasCloudflare && (
                      <span
                        title="May require Cloudflare bypass"
                        className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300"
                      >
                        CF
                      </span>
                    )}
                    {ext.isNsfw && (
                      <span className="rounded bg-rose-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-rose-300">
                        NSFW
                      </span>
                    )}
                  </div>
                  <p className="mt-0.5 truncate text-[11px] text-[#71717a]">{ext.baseUrl}</p>
                </div>

                {ext.installed && !ext.updateAvailable ? (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleUninstall(ext.id, ext.name)}
                    className="inline-flex h-8 shrink-0 items-center gap-1 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[11px] font-medium text-[#a1a1aa] hover:border-rose-500/40 hover:text-rose-300 disabled:opacity-50"
                  >
                    <span>Uninstall</span>
                  </button>
                ) : (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleInstall(ext.id, ext.name, ext.updateAvailable)}
                    className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[11px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
                  >
                    {busy ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Download className="h-3.5 w-3.5" />
                    )}
                    <span>{ext.updateAvailable ? "Update" : "Install"}</span>
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}

      {/* Extension Preferences Modal */}
      {prefsTarget && (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby="ext-prefs-title"
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
        >
          <div className="flex max-h-[85vh] w-full max-w-lg flex-col overflow-hidden rounded-2xl border border-[#27272a] bg-[#111114] shadow-2xl">
            <div className="flex items-center justify-between border-b border-[#27272a] px-5 py-3.5">
              <div className="min-w-0">
                <h2 id="ext-prefs-title" className="truncate text-[15px] font-semibold text-[#fafafa]">
                  {prefsTarget.name} Preferences
                </h2>
                <p className="text-[11px] text-[#71717a]">
                  Stored locally in SharedPreferences
                </p>
              </div>
              <button
                type="button"
                onClick={() => setPrefsTarget(null)}
                aria-label="Close preferences"
                className="flex h-8 w-8 items-center justify-center rounded-lg text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="flex-1 space-y-4 overflow-y-auto p-5">
              {prefsLoading ? (
                <div className="flex items-center gap-2 text-[13px] text-[#a1a1aa]">
                  <Loader2 className="h-4 w-4 animate-spin text-indigo-400" />
                  <span>Loading extension preferences...</span>
                </div>
              ) : prefsError ? (
                <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-3 text-[12px] text-rose-300">
                  {prefsError}
                </div>
              ) : prefsItems.length === 0 ? (
                <p className="text-[13px] text-[#a1a1aa]">
                  This extension does not expose any configurable preferences.
                </p>
              ) : (
                prefsItems.map((pref) => (
                  <div
                    key={pref.key}
                    className="space-y-2 rounded-xl border border-[#27272a] bg-[#18181b] p-3.5"
                  >
                    <div className="flex items-start justify-between gap-3">
                      <div className="min-w-0">
                        <p className="text-[13px] font-semibold text-[#fafafa]">{pref.title}</p>
                        {pref.summary && (
                          <p className="mt-0.5 text-[11px] leading-relaxed text-[#a1a1aa]">
                            {pref.summary}
                          </p>
                        )}
                      </div>
                      {pref.kind === "switch" && (
                        <input
                          type="checkbox"
                          checked={Boolean(pref.value)}
                          onChange={(e) => void handleUpdatePref(pref.key, e.target.checked)}
                          className="mt-0.5 h-4 w-4 shrink-0 accent-indigo-500"
                        />
                      )}
                    </div>

                    {pref.kind === "list" && (
                      <select
                        value={typeof pref.value === "string" ? pref.value : ""}
                        onChange={(e) => void handleUpdatePref(pref.key, e.target.value)}
                        className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] text-[#fafafa] [color-scheme:dark] focus:border-indigo-500 focus:outline-none"
                      >
                        {pref.entryValues.map((val, i) => (
                          <option key={val} value={val}>
                            {pref.entries[i] ?? val}
                          </option>
                        ))}
                      </select>
                    )}

                    {pref.kind === "multiSelect" && (
                      <div className="space-y-1.5 pt-1">
                        {pref.entryValues.map((val, i) => {
                          const selectedArr = Array.isArray(pref.value) ? pref.value : [];
                          const checked = selectedArr.includes(val);
                          return (
                            <label
                              key={val}
                              className="flex cursor-pointer items-center gap-2 text-[12px] text-[#d4d4d8]"
                            >
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={(e) => {
                                  const next = e.target.checked
                                    ? Array.from(new Set([...selectedArr, val]))
                                    : selectedArr.filter((v) => v !== val);
                                  void handleUpdatePref(pref.key, next);
                                }}
                                className="h-4 w-4 accent-indigo-500"
                              />
                              <span>{pref.entries[i] ?? val}</span>
                            </label>
                          );
                        })}
                      </div>
                    )}

                    {pref.kind === "text" && (
                      <input
                        type="text"
                        value={typeof pref.value === "string" ? pref.value : ""}
                        onChange={(e) => void handleUpdatePref(pref.key, e.target.value)}
                        className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[12px] text-[#fafafa] focus:border-indigo-500 focus:outline-none"
                      />
                    )}
                  </div>
                ))
              )}

              {/* Cloudflare / Network Overrides */}
              <div className="space-y-3 rounded-xl border border-amber-500/25 bg-[#18181b] p-3.5">
                <div>
                  <p className="text-[13px] font-semibold text-[#fafafa]">
                    Network Overrides (Cloudflare / Cookies)
                  </p>
                  <p className="mt-0.5 text-[11px] leading-relaxed text-[#a1a1aa]">
                    Optional cookies (e.g. <code className="font-mono">cf_clearance=...</code>) and
                    custom User-Agent attached to requests for this extension.
                  </p>
                </div>
                <div className="space-y-2">
                  <input
                    type="text"
                    value={netCookie}
                    onChange={(e) => setNetCookie(e.target.value)}
                    placeholder="Cookie header (name=value; ...)"
                    className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[11px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
                  />
                  <input
                    type="text"
                    value={netUserAgent}
                    onChange={(e) => setNetUserAgent(e.target.value)}
                    placeholder="Custom User-Agent (optional)"
                    className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[11px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
                  />
                  <button
                    type="button"
                    disabled={savingNet}
                    onClick={() => void handleSaveNetworkOverrides()}
                    className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-amber-500/40 bg-amber-500/15 px-3 text-[11px] font-semibold text-amber-200 hover:bg-amber-500/25 disabled:opacity-50"
                  >
                    {savingNet && <Loader2 className="h-3 w-3 animate-spin" />}
                    <span>Save Overrides</span>
                  </button>
                </div>
              </div>
            </div>

            <div className="flex justify-end border-t border-[#27272a] px-5 py-3">
              <button
                type="button"
                onClick={() => setPrefsTarget(null)}
                className="h-8 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5]"
              >
                Done
              </button>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
