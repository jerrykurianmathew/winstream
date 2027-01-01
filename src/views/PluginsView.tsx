import {
  Activity,
  ChevronDown,
  ChevronUp,
  Code2,
  Copy,
  FolderGit2,
  Loader2,
  Plus,
  Power,
  Puzzle,
  RefreshCw,
  Settings2,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { testProviderHealth, type ProviderHealthReport } from "../lib/features";
import { formatRelativeTime } from "../lib/format";
import {
  getEndpointBadgeClass,
  getFailedEndpointErrors,
  getNativeAvailabilityBadge,
} from "../lib/providerHelpers";
import {
  areAllVisibleSelected,
  areSomeVisibleSelected,
  pruneSelection,
  toggleRangeSelection,
  toggleSelectAllVisible,
  toggleSelection,
} from "../lib/selection";
import { refreshRepo, removeRepo, toggleRepo } from "../lib/tauri";
import {
  clearMovieBoxConfig,
  clearNativeProviderEndpoint,
  getMovieBoxConfig,
  getProvidersConfigJson,
  getProvidersConfigPath,
  listJsonProviders,
  listNativeProviders,
  notifyProvidersUpdated,
  reloadProviders,
  saveMovieBoxConfig,
  saveNativeProviderEndpoint,
  saveProvidersConfig,
  toggleJsonProvider,
  toggleNativeProvider,
  type JsonProviderStatus,
  type MovieBoxConfigStatus,
  type NativeProviderStatus,
} from "../lib/tauriApi";
import { hasNativeCloudStreamHost } from "../lib/cloudstreamAndroid";
import { EXT_UPDATE_COUNT_EVENT, getExtensionUpdateCount } from "../lib/homePreferences";
import { useAppStore } from "../store/useAppStore";

export function PluginsView() {
  const {
    repositories,
    setAddRepoModalOpen,
    toggleRepository,
    refreshRepository,
    removeRepository,
    refreshAll,
    setActiveView,
    pushToast,
  } = useAppStore();

  const [refreshingId, setRefreshingId] = useState<string | null>(null);
  const [selectedRepoIds, setSelectedRepoIds] = useState<Set<string>>(() => new Set());
  const lastRepoAnchorRef = useRef<string | null>(null);
  const selectAllReposRef = useRef<HTMLInputElement | null>(null);
  const [bulkRepoProgress, setBulkRepoProgress] = useState<{
    action: string;
    done: number;
    total: number;
  } | null>(null);
  const [jsonProviders, setJsonProviders] = useState<JsonProviderStatus[]>([]);
  const [builtinProviders, setBuiltinProviders] = useState<NativeProviderStatus[]>([]);
  const [togglingNativeId, setTogglingNativeId] = useState<string | null>(null);
  const [togglingJsonId, setTogglingJsonId] = useState<string | null>(null);
  const [configPath, setConfigPath] = useState("");
  const [reloadingProviders, setReloadingProviders] = useState(false);
  const [editorOpen, setEditorOpen] = useState(false);
  const [editorJson, setEditorJson] = useState("");
  const [editorError, setEditorError] = useState<string | null>(null);
  const [savingConfig, setSavingConfig] = useState(false);
  const [testingProviderId, setTestingProviderId] = useState<string | null>(null);
  const [healthReports, setHealthReports] = useState<Record<string, ProviderHealthReport>>({});
  const [mbModalOpen, setMbModalOpen] = useState(false);
  const [mbStatus, setMbStatus] = useState<MovieBoxConfigStatus | null>(null);
  const [mbHostsText, setMbHostsText] = useState("");
  const [mbSecret, setMbSecret] = useState("");
  const [mbEncoding, setMbEncoding] = useState<"utf8" | "base64">("utf8");
  const [mbCertSha256, setMbCertSha256] = useState("");
  const [mbBuildSalt, setMbBuildSalt] = useState("");
  const [mbPackageName, setMbPackageName] = useState("");
  const [mbDeviceId, setMbDeviceId] = useState("");
  const [mbAppId, setMbAppId] = useState("");
  const [mbRegion, setMbRegion] = useState("");
  const [mbUserAgent, setMbUserAgent] = useState("");
  const [mbStreamUserAgent, setMbStreamUserAgent] = useState("");
  const [mbReferer, setMbReferer] = useState("");
  const [mbError, setMbError] = useState<string | null>(null);
  const [mbAdvancedOpen, setMbAdvancedOpen] = useState(false);
  const [mbSaving, setMbSaving] = useState(false);
  const [mbClearing, setMbClearing] = useState(false);
  const [endpointModalProvider, setEndpointModalProvider] = useState<NativeProviderStatus | null>(
    null
  );
  const [endpointUrlInput, setEndpointUrlInput] = useState("");
  const [endpointError, setEndpointError] = useState<string | null>(null);
  const [endpointSaving, setEndpointSaving] = useState(false);
  const [endpointClearing, setEndpointClearing] = useState(false);
  const [extUpdateCount, setExtUpdateCount] = useState<number>(() => getExtensionUpdateCount());

  useEffect(() => {
    const syncCount = () => setExtUpdateCount(getExtensionUpdateCount());
    window.addEventListener(EXT_UPDATE_COUNT_EVENT, syncCount);
    return () => window.removeEventListener(EXT_UPDATE_COUNT_EVENT, syncCount);
  }, []);

  const handleTestProvider = async (providerId: string) => {
    setTestingProviderId(providerId);
    try {
      const report = await testProviderHealth(providerId);
      setHealthReports((prev) => ({ ...prev, [providerId]: report }));
      const failed = report.results.filter((r) => !r.ok).length;
      if (failed === 0) {
        pushToast("success", `${report.providerName}: all endpoints healthy`);
      } else {
        pushToast("info", `${report.providerName}: ${failed} endpoint check(s) flagged`);
      }
    } catch (err: unknown) {
      pushToast(
        "error",
        "Health check failed",
        err instanceof Error ? err.message : String(err)
      );
    } finally {
      setTestingProviderId(null);
    }
  };

  const loadNativeProviders = useCallback(async () => {
    try {
      const [jsonList, builtin, path] = await Promise.all([
        listJsonProviders(),
        listNativeProviders(),
        getProvidersConfigPath(),
      ]);
      setJsonProviders(jsonList);
      setBuiltinProviders(builtin);
      setConfigPath(path);
    } catch {
      // Ignore if backend unavailable
    }
  }, []);

  const handleToggleJsonProvider = async (providerId: string, nextEnabled: boolean) => {
    setTogglingJsonId(providerId);
    try {
      const updated = await toggleJsonProvider(providerId, nextEnabled);
      setJsonProviders(updated);
      notifyProvidersUpdated();
      const target = updated.find((p) => p.id === providerId);
      pushToast(
        "success",
        `${target?.name ?? providerId} ${nextEnabled ? "enabled" : "disabled"}`
      );
    } catch (err: unknown) {
      pushToast(
        "error",
        "Failed to update JSON REST provider",
        err instanceof Error ? err.message : String(err)
      );
    } finally {
      setTogglingJsonId(null);
    }
  };

  const handleToggleBuiltin = async (providerId: string, nextEnabled: boolean) => {
    setTogglingNativeId(providerId);
    try {
      const updated = await toggleNativeProvider(providerId, nextEnabled);
      setBuiltinProviders(updated);
      notifyProvidersUpdated();
      const target = updated.find((p) => p.id === providerId);
      pushToast(
        "success",
        `${target?.name ?? providerId} ${nextEnabled ? "enabled" : "disabled"}`
      );
    } catch (err: unknown) {
      pushToast(
        "error",
        "Failed to update native provider",
        err instanceof Error ? err.message : String(err)
      );
    } finally {
      setTogglingNativeId(null);
    }
  };

  useEffect(() => {
    void loadNativeProviders();
  }, [loadNativeProviders]);

  useEffect(() => {
    if (!mbModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setMbModalOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mbModalOpen]);

  useEffect(() => {
    if (!endpointModalProvider) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setEndpointModalProvider(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [endpointModalProvider]);

  const handleOpenEndpointConfig = (provider: NativeProviderStatus) => {
    setEndpointError(null);
    setEndpointModalProvider(provider);
    setEndpointUrlInput(provider.endpointUrl ?? provider.defaultEndpointUrl ?? "");
  };

  const handleSaveEndpointConfig = async () => {
    if (!endpointModalProvider) return;
    setEndpointSaving(true);
    setEndpointError(null);
    try {
      const updated = await saveNativeProviderEndpoint(
        endpointModalProvider.id,
        endpointUrlInput.trim()
      );
      setBuiltinProviders(updated);
      notifyProvidersUpdated();
      setEndpointModalProvider(null);
      pushToast("success", `Saved ${endpointModalProvider.name} endpoint (applied immediately)`);
    } catch (err: unknown) {
      setEndpointError(err instanceof Error ? err.message : String(err));
    } finally {
      setEndpointSaving(false);
    }
  };

  const handleClearEndpointConfig = async () => {
    if (!endpointModalProvider) return;
    setEndpointClearing(true);
    setEndpointError(null);
    try {
      const updated = await clearNativeProviderEndpoint(endpointModalProvider.id);
      setBuiltinProviders(updated);
      notifyProvidersUpdated();
      setEndpointModalProvider(null);
      pushToast("success", `Reset ${endpointModalProvider.name} to default endpoint`);
    } catch (err: unknown) {
      setEndpointError(err instanceof Error ? err.message : String(err));
    } finally {
      setEndpointClearing(false);
    }
  };

  const handleOpenMovieBoxConfig = async () => {
    setMbError(null);
    setMbSecret("");
    try {
      const status = await getMovieBoxConfig();
      setMbStatus(status);
      setMbHostsText(status.hosts.join("\n"));
      setMbEncoding(status.secretEncoding === "base64" ? "base64" : "utf8");
      setMbCertSha256(status.clientBuildCertSha256 ?? "");
      setMbBuildSalt(status.clientBuildSalt ?? "");
      setMbPackageName(status.gslbPackageName ?? "");
      setMbDeviceId(status.gslbDeviceId ?? "");
      setMbAppId(status.appId ?? "");
      setMbRegion(status.region ?? "");
      setMbUserAgent(status.userAgent);
      setMbStreamUserAgent(status.streamUserAgent ?? "");
      setMbReferer(status.streamReferer);
      setMbAdvancedOpen(
        Boolean(
          status.appId?.trim() ||
            status.region?.trim() ||
            status.streamUserAgent?.trim() ||
            status.streamReferer?.trim()
        )
      );
      setMbModalOpen(true);
    } catch (err: unknown) {
      pushToast(
        "error",
        "Failed to load MovieBox-Compatible API (Custom) configuration",
        err instanceof Error ? err.message : String(err)
      );
    }
  };

  const handleSaveMovieBoxConfig = async () => {
    setMbSaving(true);
    setMbError(null);
    try {
      const hosts = mbHostsText
        .split(/[\n,]+/)
        .map((s) => s.trim())
        .filter((s) => s.length > 0);
      const updated = await saveMovieBoxConfig({
        hosts,
        secret: mbSecret.trim().length > 0 ? mbSecret.trim() : null,
        secretEncoding: mbEncoding,
        clientBuildCertSha256: mbCertSha256.trim().length > 0 ? mbCertSha256.trim() : null,
        clientBuildSalt: mbBuildSalt.trim().length > 0 ? mbBuildSalt.trim() : null,
        gslbPackageName: mbPackageName.trim().length > 0 ? mbPackageName.trim() : null,
        gslbDeviceId: mbDeviceId.trim().length > 0 ? mbDeviceId.trim() : null,
        appId: mbAppId.trim().length > 0 ? mbAppId.trim() : null,
        region: mbRegion.trim().length > 0 ? mbRegion.trim() : null,
        userAgent: mbUserAgent.trim().length > 0 ? mbUserAgent.trim() : null,
        streamUserAgent: mbStreamUserAgent.trim().length > 0 ? mbStreamUserAgent.trim() : null,
        streamReferer: mbReferer.trim().length > 0 ? mbReferer.trim() : null,
      });
      setBuiltinProviders(updated);
      notifyProvidersUpdated();
      setMbSecret("");
      setMbModalOpen(false);
      pushToast("success", "MovieBox-Compatible API (Custom) saved (applied immediately)");
    } catch (err: unknown) {
      setMbError(err instanceof Error ? err.message : String(err));
    } finally {
      setMbSaving(false);
    }
  };

  const handleClearMovieBoxConfig = async () => {
    setMbClearing(true);
    setMbError(null);
    try {
      const updated = await clearMovieBoxConfig();
      setBuiltinProviders(updated);
      notifyProvidersUpdated();
      const nextStatus = await getMovieBoxConfig();
      setMbStatus(nextStatus);
      setMbHostsText(nextStatus.hosts.join("\n"));
      setMbSecret("");
      setMbEncoding(nextStatus.secretEncoding === "base64" ? "base64" : "utf8");
      setMbCertSha256(nextStatus.clientBuildCertSha256 ?? "");
      setMbBuildSalt(nextStatus.clientBuildSalt ?? "");
      setMbPackageName(nextStatus.gslbPackageName ?? "");
      setMbDeviceId(nextStatus.gslbDeviceId ?? "");
      setMbAppId(nextStatus.appId ?? "");
      setMbRegion(nextStatus.region ?? "");
      setMbUserAgent(nextStatus.userAgent);
      setMbStreamUserAgent(nextStatus.streamUserAgent ?? "");
      setMbReferer(nextStatus.streamReferer);
      setMbAdvancedOpen(false);
      pushToast("success", "Cleared saved MovieBox-Compatible API (Custom) configuration");
    } catch (err: unknown) {
      setMbError(err instanceof Error ? err.message : String(err));
    } finally {
      setMbClearing(false);
    }
  };

  const handleReloadProviders = async () => {
    setReloadingProviders(true);
    try {
      await reloadProviders();
      const jsonList = await listJsonProviders();
      setJsonProviders(jsonList);
      notifyProvidersUpdated();
      const activeCount = jsonList.filter((p) => p.enabled).length;
      pushToast("success", `Reloaded providers.json (${activeCount} enabled)`);
    } catch (err: unknown) {
      pushToast("error", "Failed to reload providers.json", err instanceof Error ? err.message : String(err));
    } finally {
      setReloadingProviders(false);
    }
  };

  const handleOpenEditor = async () => {
    setEditorError(null);
    try {
      const raw = await getProvidersConfigJson();
      setEditorJson(raw);
      setEditorOpen(true);
    } catch (err: unknown) {
      pushToast("error", "Failed to read providers.json", err instanceof Error ? err.message : String(err));
    }
  };

  const handleSaveEditor = async () => {
    setSavingConfig(true);
    setEditorError(null);
    try {
      await saveProvidersConfig(editorJson);
      const jsonList = await listJsonProviders();
      setJsonProviders(jsonList);
      notifyProvidersUpdated();
      setEditorOpen(false);
      const activeCount = jsonList.filter((p) => p.enabled).length;
      pushToast("success", `Saved providers.json (${activeCount} enabled)`);
    } catch (err: unknown) {
      setEditorError(err instanceof Error ? err.message : String(err));
    } finally {
      setSavingConfig(false);
    }
  };

  const handleRefresh = async (repoId: string) => {
    setRefreshingId(repoId);
    try {
      await refreshRepository(repoId);
    } finally {
      setRefreshingId(null);
    }
  };

  const repoIds = useMemo(() => repositories.map((r) => r.id), [repositories]);
  const effectiveSelectedRepoIds = useMemo(
    () => pruneSelection(selectedRepoIds, repoIds),
    [selectedRepoIds, repoIds]
  );
  const allReposSelected = useMemo(
    () => areAllVisibleSelected(effectiveSelectedRepoIds, repoIds),
    [effectiveSelectedRepoIds, repoIds]
  );
  const someReposSelected = useMemo(
    () => areSomeVisibleSelected(effectiveSelectedRepoIds, repoIds),
    [effectiveSelectedRepoIds, repoIds]
  );

  useEffect(() => {
    if (selectAllReposRef.current) {
      selectAllReposRef.current.indeterminate = someReposSelected;
    }
  }, [someReposSelected]);

  const selectedRepos = useMemo(
    () => repositories.filter((r) => effectiveSelectedRepoIds.has(r.id)),
    [repositories, effectiveSelectedRepoIds]
  );
  const selectedDisabledRepos = useMemo(
    () => selectedRepos.filter((r) => !r.enabled),
    [selectedRepos]
  );
  const selectedEnabledRepos = useMemo(
    () => selectedRepos.filter((r) => r.enabled),
    [selectedRepos]
  );
  const selectedRefreshableRepos = useMemo(
    () => selectedRepos.filter((r) => Boolean(r.sourceUrl)),
    [selectedRepos]
  );
  const isBulkRepoBusy = bulkRepoProgress !== null;

  const handleToggleRepoSelect = (repoId: string, shiftKey: boolean) => {
    setSelectedRepoIds((prev) => {
      const clean = pruneSelection(prev, repoIds);
      return shiftKey
        ? toggleRangeSelection(clean, repoIds, lastRepoAnchorRef.current, repoId)
        : toggleSelection(clean, repoId);
    });
    lastRepoAnchorRef.current = repoId;
  };

  const handleToggleSelectAllRepos = () => {
    setSelectedRepoIds((prev) =>
      toggleSelectAllVisible(pruneSelection(prev, repoIds), repoIds)
    );
  };

  const clearRepoSelection = () => {
    setSelectedRepoIds(new Set());
    lastRepoAnchorRef.current = null;
  };

  const handleBulkToggleRepos = async (targets: typeof selectedRepos, nextEnabled: boolean) => {
    if (targets.length === 0 || isBulkRepoBusy) return;
    const action = nextEnabled ? "Enabling" : "Disabling";
    setBulkRepoProgress({ action, done: 0, total: targets.length });
    let okCount = 0;
    let failCount = 0;
    for (let i = 0; i < targets.length; i += 1) {
      const target = targets[i];
      if (!target) continue;
      try {
        await toggleRepo(target.id, nextEnabled);
        okCount += 1;
      } catch {
        failCount += 1;
      }
      setBulkRepoProgress({ action, done: i + 1, total: targets.length });
    }
    await refreshAll();
    setBulkRepoProgress(null);
    clearRepoSelection();
    pushToast(
      failCount === 0 ? "success" : "error",
      `${nextEnabled ? "Enabled" : "Disabled"} ${okCount}/${targets.length} repo(s)`,
      failCount > 0 ? `${failCount} failed.` : undefined
    );
  };

  const handleBulkRefreshRepos = async () => {
    const targets = selectedRefreshableRepos;
    if (targets.length === 0 || isBulkRepoBusy) return;
    setBulkRepoProgress({ action: "Refreshing", done: 0, total: targets.length });
    let okCount = 0;
    let failCount = 0;
    for (let i = 0; i < targets.length; i += 1) {
      const target = targets[i];
      if (!target) continue;
      try {
        await refreshRepo(target.id);
        okCount += 1;
      } catch {
        failCount += 1;
      }
      setBulkRepoProgress({ action: "Refreshing", done: i + 1, total: targets.length });
    }
    await refreshAll();
    setBulkRepoProgress(null);
    clearRepoSelection();
    pushToast(
      failCount === 0 ? "success" : okCount > 0 ? "info" : "error",
      `Refreshed ${okCount}/${targets.length} repo(s)`,
      failCount > 0 ? `${failCount} failed.` : undefined
    );
  };

  const handleBulkRemoveRepos = async () => {
    const targets = selectedRepos;
    if (targets.length === 0 || isBulkRepoBusy) return;
    setBulkRepoProgress({ action: "Removing", done: 0, total: targets.length });
    let okCount = 0;
    let failCount = 0;
    for (let i = 0; i < targets.length; i += 1) {
      const target = targets[i];
      if (!target) continue;
      try {
        await removeRepo(target.id);
        okCount += 1;
      } catch {
        failCount += 1;
      }
      setBulkRepoProgress({ action: "Removing", done: i + 1, total: targets.length });
    }
    await refreshAll();
    setBulkRepoProgress(null);
    clearRepoSelection();
    pushToast(
      failCount === 0 ? "info" : "error",
      `Removed ${okCount}/${targets.length} repo(s)`,
      failCount > 0 ? `${failCount} failed.` : undefined
    );
  };

  return (
    <section aria-labelledby="plugins-heading" className="space-y-5">
      {/* Unified Sources Switcher */}
      <div
        role="tablist"
        aria-label="Source management views"
        className="inline-flex max-w-full flex-wrap items-center gap-1 rounded-xl border border-[#27272a] bg-[#111114] p-1"
      >
        <button
          type="button"
          role="tab"
          aria-selected={false}
          onClick={() => setActiveView("extensions")}
          className="inline-flex h-8 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:bg-[#18181b] hover:text-[#fafafa]"
        >
          <Puzzle className="h-3.5 w-3.5 text-indigo-400" />
          <span>{hasNativeCloudStreamHost() ? "Extensions (CS3 & JS)" : "JS Extensions"}</span>
          {extUpdateCount > 0 && (
            <span className="rounded-full bg-indigo-500 px-1.5 py-0.5 text-[10px] font-bold text-white tabular-nums">
              {extUpdateCount}
            </span>
          )}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={true}
          className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[12px] font-semibold text-white"
        >
          <FolderGit2 className="h-3.5 w-3.5" />
          <span>Addons &amp; API Providers</span>
        </button>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 id="plugins-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Addons &amp; API Providers
          </h1>
          <p className="mt-0.5 text-[12px] text-[#a1a1aa]">
            Manage Stremio addons, JSON catalog manifests, and built-in API providers
          </p>
        </div>

        <div className="flex items-center gap-2.5">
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

      {/* Built-in Native Rust Providers */}
      {builtinProviders.length > 0 && (
        <div className="space-y-3 rounded-xl border border-[#27272a] bg-[#18181b] p-4">
          <div className="min-w-0">
            <h2 className="text-[14px] font-semibold text-[#fafafa]">
              Built-in Native Providers
            </h2>
            <p className="mt-0.5 text-[11px] text-[#71717a]">
              Compiled HTML/API integrations — enable or disable sources for Search &amp; fallback
              playback. Changing environment variables requires restarting WinStream. Settings saved
              via Configure apply immediately.
            </p>
          </div>
          <div className="space-y-2">
            {builtinProviders.map((p) => {
              const report = healthReports[p.id];
              const failedErrors = getFailedEndpointErrors(report?.results);
              const isTesting = testingProviderId === p.id;
              const isToggling = togglingNativeId === p.id;
              const availabilityBadge = getNativeAvailabilityBadge(p);
              return (
                <div
                  key={p.id}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[#27272a] bg-[#111114] px-3 py-2.5"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[12px] font-semibold text-[#fafafa]">{p.name}</span>
                      <span className="rounded border border-indigo-500/30 bg-indigo-500/10 px-1.5 py-0.5 font-mono text-[10px] text-indigo-300">
                        {p.kind}
                      </span>
                      <span
                        className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${availabilityBadge.className}`}
                      >
                        {availabilityBadge.label}
                      </span>
                      {p.configSource && p.configSource !== "default" && (
                        <span className="rounded border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1aa]">
                          source: {p.configSource}
                        </span>
                      )}
                      {report &&
                        report.results.map((r) => (
                          <span
                            key={`${p.id}-${r.endpoint}`}
                            title={r.error ?? `${r.itemCount} items in ${r.latencyMs}ms`}
                            className={`rounded px-1.5 py-0.5 font-mono text-[10px] tabular-nums ${getEndpointBadgeClass(r)}`}
                          >
                            {r.endpoint}: {r.ok ? `${r.itemCount} (${r.latencyMs}ms)` : "err"}
                          </span>
                        ))}
                    </div>
                    <p className="text-[11px] text-[#a1a1aa]">{p.description}</p>
                    {p.enabled && !p.configured && (
                      <p className="text-[11px] text-amber-300/90">
                        Not queried in Search until required configuration is provided.
                      </p>
                    )}
                    {p.statusNote && (
                      <p className="text-[11px] text-[#71717a]">{p.statusNote}</p>
                    )}
                    {p.envVars && p.envVars.length > 0 && (
                      <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                        <span className="text-[10px] text-[#71717a]">Env:</span>
                        {p.envVars.map((envVar) => (
                          <code
                            key={envVar}
                            className="rounded border border-[#27272a] bg-[#09090b] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1aa]"
                          >
                            {envVar}
                          </code>
                        ))}
                      </div>
                    )}
                    {failedErrors.length > 0 && (
                      <div className="mt-1 space-y-1">
                        {failedErrors.map((fe) => (
                          <div
                            key={`${p.id}-err-${fe.endpoint}`}
                            className="flex items-start justify-between gap-2 rounded-md border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-[11px] text-rose-200"
                          >
                            <span className="min-w-0 break-words [overflow-wrap:anywhere] font-mono">
                              {fe.endpoint}: {fe.message}
                            </span>
                            <button
                              type="button"
                              aria-label={`Copy ${p.name} ${fe.endpoint} error`}
                              onClick={() => {
                                void navigator.clipboard
                                  ?.writeText(`${fe.endpoint}: ${fe.message}`)
                                  .then(() => pushToast("info", "Copied error details"))
                                  .catch(() => {});
                              }}
                              className="shrink-0 rounded p-0.5 text-rose-300 hover:bg-rose-500/20 hover:text-rose-100"
                            >
                              <Copy className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    {p.supportsUiConfig && (
                      <button
                        type="button"
                        onClick={() => {
                          if (p.id === "moviebox") {
                            void handleOpenMovieBoxConfig();
                          } else {
                            handleOpenEndpointConfig(p);
                          }
                        }}
                        className="inline-flex h-7 items-center gap-1 rounded-md border border-[#27272a] bg-[#18181b] px-2.5 text-[11px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
                      >
                        <Settings2 className="h-3 w-3 text-indigo-400" />
                        <span>Configure</span>
                      </button>
                    )}
                    {p.enabled && p.configured && (
                      <button
                        type="button"
                        disabled={isTesting}
                        onClick={() => void handleTestProvider(p.id)}
                        className="inline-flex h-7 items-center gap-1 rounded-md border border-[#27272a] bg-[#18181b] px-2.5 text-[11px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
                      >
                        <Activity
                          className={`h-3 w-3 ${isTesting ? "animate-pulse text-indigo-400" : "text-indigo-400"}`}
                        />
                        <span>{isTesting ? "Testing..." : "Test"}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      role="switch"
                      aria-checked={p.enabled}
                      aria-label={`Toggle ${p.name}`}
                      disabled={isToggling}
                      onClick={() => void handleToggleBuiltin(p.id, !p.enabled)}
                      className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60 ${
                        p.enabled
                          ? "border-indigo-500 bg-[#6366f1]"
                          : "border-[#3f3f46] bg-[#27272a]"
                      }`}
                    >
                      <span
                        className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform duration-150 ${
                          p.enabled ? "translate-x-5" : "translate-x-1"
                        }`}
                      />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Configurable JSON REST Providers (providers.json) */}
      <div className="space-y-3 rounded-xl border border-[#27272a] bg-[#18181b] p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0">
            <h2 className="text-[14px] font-semibold text-[#fafafa]">
              JSON REST Providers (providers.json)
            </h2>
            {configPath && (
              <p className="mt-0.5 truncate font-mono text-[11px] text-[#71717a]" title={configPath}>
                {configPath}
              </p>
            )}
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <button
              type="button"
              onClick={() => void handleOpenEditor()}
              className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23]"
            >
              <Code2 className="h-3.5 w-3.5 text-indigo-400" />
              <span>Edit JSON</span>
            </button>
            <button
              type="button"
              disabled={reloadingProviders}
              onClick={() => void handleReloadProviders()}
              className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-60"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${reloadingProviders ? "animate-spin text-indigo-400" : ""}`}
              />
              <span>Reload</span>
            </button>
          </div>
        </div>
        <div className="space-y-2">
          {jsonProviders.length === 0 ? (
            <span className="text-[12px] text-[#71717a]">No JSON REST providers configured.</span>
          ) : (
            jsonProviders.map((p) => {
              const report = healthReports[p.id];
              const failedErrors = getFailedEndpointErrors(report?.results);
              const isTesting = testingProviderId === p.id;
              const isToggling = togglingJsonId === p.id;
              return (
                <div
                  key={p.id}
                  className="space-y-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 py-2"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-[12px] font-medium text-[#fafafa]">{p.name}</span>
                    <span className="rounded border border-indigo-500/30 bg-indigo-500/10 px-1.5 py-0.5 font-mono text-[10px] text-indigo-300">
                      {p.kind}
                    </span>
                    <span
                      className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${
                        p.enabled
                          ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                          : "border-[#3f3f46] bg-[#18181b] text-[#a1a1aa]"
                      }`}
                    >
                      {p.enabled ? "Active" : "Disabled"}
                    </span>
                    {report &&
                      report.results.map((r) => (
                        <span
                          key={`${p.id}-${r.endpoint}`}
                          title={r.error ?? `${r.itemCount} items in ${r.latencyMs}ms`}
                          className={`rounded px-1.5 py-0.5 font-mono text-[10px] tabular-nums ${getEndpointBadgeClass(r)}`}
                        >
                          {r.endpoint}: {r.ok ? `${r.itemCount} (${r.latencyMs}ms)` : "err"}
                        </span>
                      ))}
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    {p.enabled && (
                      <button
                        type="button"
                        disabled={isTesting}
                        onClick={() => void handleTestProvider(p.id)}
                        className="inline-flex h-7 items-center gap-1 rounded-md border border-[#27272a] bg-[#18181b] px-2.5 text-[11px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
                      >
                        <Activity
                          className={`h-3 w-3 ${isTesting ? "animate-pulse text-indigo-400" : "text-indigo-400"}`}
                        />
                        <span>{isTesting ? "Testing..." : "Test"}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      role="switch"
                      aria-checked={p.enabled}
                      aria-label={`Toggle ${p.name}`}
                      disabled={isToggling}
                      onClick={() => void handleToggleJsonProvider(p.id, !p.enabled)}
                      className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60 ${
                        p.enabled
                          ? "border-indigo-500 bg-[#6366f1]"
                          : "border-[#3f3f46] bg-[#27272a]"
                      }`}
                    >
                      <span
                        className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform duration-150 ${
                          p.enabled ? "translate-x-5" : "translate-x-1"
                        }`}
                      />
                    </button>
                  </div>
                  </div>
                  {failedErrors.length > 0 && (
                    <div className="space-y-1">
                      {failedErrors.map((fe) => (
                        <div
                          key={`${p.id}-err-${fe.endpoint}`}
                          className="flex items-start justify-between gap-2 rounded-md border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-[11px] text-rose-200"
                        >
                          <span className="min-w-0 break-words [overflow-wrap:anywhere] font-mono">
                            {fe.endpoint}: {fe.message}
                          </span>
                          <button
                            type="button"
                            aria-label={`Copy ${p.name} ${fe.endpoint} error`}
                            onClick={() => {
                              void navigator.clipboard
                                ?.writeText(`${fe.endpoint}: ${fe.message}`)
                                .then(() => pushToast("info", "Copied error details"))
                                .catch(() => {});
                            }}
                            className="shrink-0 rounded p-0.5 text-rose-300 hover:bg-rose-500/20 hover:text-rose-100"
                          >
                            <Copy className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              );
            })
          )}
        </div>
      </div>

      {repositories.length === 0 ? (
        <EmptyState
          icon={FolderGit2}
          title="No repositories installed"
          description="Add a WinStream JSON repository URL or import a local manifest."
          actionLabel="Add Repository"
          onAction={() => setAddRepoModalOpen(true)}
        />
      ) : (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-xl border border-[#27272a] bg-[#18181b] px-3 py-2">
            <div className="flex flex-wrap items-center gap-3">
              <label className="flex min-h-[36px] cursor-pointer items-center gap-2 text-[12px] font-medium text-[#fafafa]">
                <input
                  ref={selectAllReposRef}
                  type="checkbox"
                  checked={allReposSelected}
                  disabled={isBulkRepoBusy}
                  onChange={handleToggleSelectAllRepos}
                  className="h-4 w-4 accent-indigo-500 disabled:opacity-50"
                />
                <span>
                  {allReposSelected
                    ? `Deselect All (${repositories.length})`
                    : `Select All (${repositories.length})`}
                </span>
              </label>
              {effectiveSelectedRepoIds.size > 0 && (
                <span className="rounded-md bg-indigo-500/15 px-2 py-0.5 text-[11px] font-semibold text-indigo-300 tabular-nums">
                  {effectiveSelectedRepoIds.size} selected
                </span>
              )}
              {bulkRepoProgress && (
                <span className="inline-flex items-center gap-1.5 text-[11px] text-[#a1a1aa] tabular-nums">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                  <span>
                    {bulkRepoProgress.action} {bulkRepoProgress.done}/{bulkRepoProgress.total}...
                  </span>
                </span>
              )}
            </div>

            {effectiveSelectedRepoIds.size > 0 && (
              <div className="flex flex-wrap items-center gap-2">
                {selectedDisabledRepos.length > 0 && (
                  <button
                    type="button"
                    disabled={isBulkRepoBusy}
                    onClick={() => void handleBulkToggleRepos(selectedDisabledRepos, true)}
                    className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-emerald-500/35 bg-emerald-500/10 px-3 text-[11px] font-semibold text-emerald-300 hover:bg-emerald-500/20 disabled:opacity-50"
                  >
                    <Power className="h-3.5 w-3.5" />
                    <span>Enable Selected ({selectedDisabledRepos.length})</span>
                  </button>
                )}
                {selectedEnabledRepos.length > 0 && (
                  <button
                    type="button"
                    disabled={isBulkRepoBusy}
                    onClick={() => void handleBulkToggleRepos(selectedEnabledRepos, false)}
                    className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#3f3f46] bg-[#111114] px-3 text-[11px] font-semibold text-[#e4e4e7] hover:bg-[#1f1f23] disabled:opacity-50"
                  >
                    <Power className="h-3.5 w-3.5" />
                    <span>Disable Selected ({selectedEnabledRepos.length})</span>
                  </button>
                )}
                {selectedRefreshableRepos.length > 0 && (
                  <button
                    type="button"
                    disabled={isBulkRepoBusy}
                    onClick={() => void handleBulkRefreshRepos()}
                    className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#111114] px-3 text-[11px] font-semibold text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
                  >
                    <RefreshCw className="h-3.5 w-3.5 text-indigo-400" />
                    <span>Refresh Selected ({selectedRefreshableRepos.length})</span>
                  </button>
                )}
                <button
                  type="button"
                  disabled={isBulkRepoBusy}
                  onClick={() => void handleBulkRemoveRepos()}
                  className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 text-[11px] font-semibold text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  <span>Remove Selected ({selectedRepos.length})</span>
                </button>
                <button
                  type="button"
                  disabled={isBulkRepoBusy}
                  onClick={clearRepoSelection}
                  className="inline-flex h-8 items-center rounded-lg border border-[#27272a] bg-[#111114] px-2.5 text-[11px] font-medium text-[#a1a1aa] hover:text-[#fafafa] disabled:opacity-50"
                >
                  Clear
                </button>
              </div>
            )}
          </div>

          {repositories.map((repo) => {
            const isRefreshing = refreshingId === repo.id;
            const isSelected = effectiveSelectedRepoIds.has(repo.id);
            return (
              <div
                key={repo.id}
                className={`flex flex-wrap items-center justify-between gap-3 rounded-xl border p-4 transition-colors ${
                  isSelected
                    ? "border-indigo-500/50 bg-indigo-500/[0.06]"
                    : "border-[#27272a] bg-[#18181b]"
                }`}
              >
                <label className="flex min-h-[44px] min-w-[32px] shrink-0 cursor-pointer items-center justify-center">
                  <input
                    type="checkbox"
                    checked={isSelected}
                    disabled={isBulkRepoBusy}
                    aria-label={`Select ${repo.name}`}
                    onChange={() => {}}
                    onClick={(e) => handleToggleRepoSelect(repo.id, e.shiftKey)}
                    className="h-4 w-4 accent-indigo-500 disabled:opacity-50"
                  />
                </label>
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
                      disabled={isRefreshing || isBulkRepoBusy}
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
                    disabled={isBulkRepoBusy}
                    onClick={() => void toggleRepository(repo.id, !repo.enabled)}
                    className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-60 ${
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
                    disabled={isBulkRepoBusy}
                    onClick={() => void removeRepository(repo.id)}
                    aria-label={`Remove ${repo.name}`}
                    title="Remove repository"
                    className="flex h-8 w-8 items-center justify-center rounded-lg border border-[#27272a] bg-[#111114] text-[#71717a] hover:border-red-500/40 hover:text-red-400 disabled:opacity-50"
                  >
                    <Trash2 className="h-4 w-4" />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}

      {mbModalOpen && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Configure MovieBox-Compatible API (Custom)"
          className="fixed inset-0 z-50 flex items-center justify-center bg-[#09090b]/80 p-4"
          onClick={() => setMbModalOpen(false)}
        >
          <div
            className="flex max-h-[88vh] w-full max-w-xl flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between border-b border-[#27272a] px-5 py-3.5">
              <div>
                <h2 className="text-[15px] font-semibold text-[#fafafa]">
                  Configure MovieBox-Compatible API (Custom)
                </h2>
                {mbStatus && (
                  <p className="mt-0.5 text-[11px] text-[#71717a]">
                    Config source:{" "}
                    <span className="font-mono text-[#a1a1aa]">{mbStatus.configSource}</span> ·
                    Secret source:{" "}
                    <span className="font-mono text-[#a1a1aa]">{mbStatus.secretSource}</span>
                  </p>
                )}
              </div>
              <button
                type="button"
                onClick={() => setMbModalOpen(false)}
                aria-label="Close MovieBox-Compatible API (Custom) configuration"
                className="flex h-8 w-8 items-center justify-center rounded-lg text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="flex flex-1 flex-col gap-3.5 overflow-y-auto p-5">
              <p className="rounded-lg border border-amber-500/30 bg-amber-500/10 p-2.5 text-[11px] leading-relaxed text-amber-200">
                Requires an authorized compatible API endpoint you control or have permission to
                access. This adapter is <strong>not</strong> automatically connected to the public
                MovieBox service, and WinStream does not embed third-party signing secrets,
                certificates, or salts. The main HMAC secret is saved in OS Credential Manager /
                Keychain on Windows &amp; macOS (or an app-private encrypted file inside{" "}
                <code className="font-mono">app_data_dir</code> on Android/Linux). Non-secret
                protocol parameters are stored in <code className="font-mono">native_providers.json</code>.
              </p>

              {mbStatus?.configError && (
                <div className="break-words [overflow-wrap:anywhere] rounded-lg border border-red-500/35 bg-red-500/10 p-2.5 text-[11px] text-red-300">
                  Current error: {mbStatus.configError}
                </div>
              )}

              <label className="space-y-1">
                <span className="text-[12px] font-medium text-[#fafafa]">
                  API Host URL(s){" "}
                  <span className="text-[11px] font-normal text-[#71717a]">
                    (comma or newline separated)
                  </span>
                </span>
                <textarea
                  value={mbHostsText}
                  onChange={(e) => setMbHostsText(e.target.value)}
                  rows={2}
                  spellCheck={false}
                  placeholder="https://api.example.com"
                  className="w-full resize-none rounded-lg border border-[#27272a] bg-[#09090b] p-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                />
              </label>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                <label className="space-y-1 sm:col-span-2">
                  <span className="text-[12px] font-medium text-[#fafafa]">
                    Main HMAC Gateway Secret (<code className="font-mono text-[11px] text-[#a1a1aa]">x-tr-signature</code>){" "}
                    <span className="text-[11px] font-normal text-[#71717a]">
                      ({mbStatus?.hasSecret ? "blank keeps current" : "required"})
                    </span>
                  </span>
                  <input
                    type="password"
                    autoComplete="new-password"
                    spellCheck={false}
                    value={mbSecret}
                    onChange={(e) => setMbSecret(e.target.value)}
                    placeholder={mbStatus?.hasSecret ? "•••••••• (stored)" : "Enter signing key"}
                    className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                  />
                </label>

                <label className="space-y-1">
                  <span className="text-[12px] font-medium text-[#fafafa]">Secret Encoding</span>
                  <select
                    value={mbEncoding}
                    onChange={(e) =>
                      setMbEncoding(e.target.value === "base64" ? "base64" : "utf8")
                    }
                    className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 text-[12px] text-[#fafafa] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                  >
                    <option value="base64">base64</option>
                    <option value="utf8">utf8</option>
                  </select>
                </label>
              </div>

              <div className="space-y-2.5 rounded-lg border border-[#27272a] bg-[#111114] p-3">
                <div>
                  <h3 className="text-[12px] font-semibold text-[#fafafa]">
                    Client-Build Signing (<code className="font-mono text-[11px] text-[#a1a1aa]">X-Client-Build</code>)
                  </h3>
                  <p className="text-[11px] text-[#71717a]">
                    Optional. Computes <code className="font-mono">MD5(cert_sha256 + salt + stamp)</code>.
                  </p>
                </div>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <label className="block space-y-1">
                    <span className="text-[12px] font-medium text-[#fafafa]">
                      Certificate SHA-256{" "}
                      <span className="text-[11px] font-normal text-[#71717a]">(optional)</span>
                    </span>
                    <input
                      type="text"
                      spellCheck={false}
                      value={mbCertSha256}
                      onChange={(e) => setMbCertSha256(e.target.value)}
                      placeholder="64-char SHA-256 hex"
                      className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                    />
                  </label>
                  <label className="block space-y-1">
                    <span className="text-[12px] font-medium text-[#fafafa]">
                      Build Tag Salt{" "}
                      <span className="text-[11px] font-normal text-[#71717a]">(optional)</span>
                    </span>
                    <input
                      type="text"
                      spellCheck={false}
                      value={mbBuildSalt}
                      onChange={(e) => setMbBuildSalt(e.target.value)}
                      placeholder="Build salt string"
                      className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                    />
                  </label>
                </div>
              </div>

              <div className="space-y-2.5 rounded-lg border border-[#27272a] bg-[#111114] p-3">
                <div>
                  <h3 className="text-[12px] font-semibold text-[#fafafa]">
                    GSLB Signature (<code className="font-mono text-[11px] text-[#a1a1aa]">X-Gslb-Sign</code>)
                  </h3>
                  <p className="text-[11px] text-[#71717a]">
                    Optional. Sent when Package Name is set as{" "}
                    <code className="font-mono">SHA256(package + SHA256(device_id))</code>.
                  </p>
                </div>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <label className="block space-y-1">
                    <span className="text-[12px] font-medium text-[#fafafa]">
                      Package Name{" "}
                      <span className="text-[11px] font-normal text-[#71717a]">(optional)</span>
                    </span>
                    <input
                      type="text"
                      spellCheck={false}
                      value={mbPackageName}
                      onChange={(e) => setMbPackageName(e.target.value)}
                      placeholder="com.example.app"
                      className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                    />
                  </label>
                  <label className="block space-y-1">
                    <span className="text-[12px] font-medium text-[#fafafa]">
                      Device ID{" "}
                      <span className="text-[11px] font-normal text-[#71717a]">
                        (auto 32-hex if blank)
                      </span>
                    </span>
                    <input
                      type="text"
                      spellCheck={false}
                      value={mbDeviceId}
                      onChange={(e) => setMbDeviceId(e.target.value)}
                      placeholder="Auto-generated per session"
                      className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                    />
                  </label>
                </div>
              </div>

              <div className="rounded-lg border border-[#27272a] bg-[#111114]">
                <button
                  type="button"
                  aria-expanded={mbAdvancedOpen}
                  aria-controls="mb-advanced-options"
                  onClick={() => setMbAdvancedOpen((open) => !open)}
                  className="flex w-full items-center justify-between px-3 py-2 text-left text-[12px] font-medium text-[#a1a1aa] hover:text-[#fafafa]"
                >
                  <span>Advanced Options (App ID, Region, Headers)</span>
                  {mbAdvancedOpen ? (
                    <ChevronUp className="h-4 w-4 shrink-0" />
                  ) : (
                    <ChevronDown className="h-4 w-4 shrink-0" />
                  )}
                </button>
                {mbAdvancedOpen && (
                  <div
                    id="mb-advanced-options"
                    className="space-y-3 border-t border-[#27272a] p-3"
                  >
                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                      <label className="block space-y-1">
                        <span className="text-[12px] font-medium text-[#fafafa]">
                          App ID{" "}
                          <span className="text-[11px] font-normal text-[#71717a]">
                            (<code className="font-mono">appid</code> header)
                          </span>
                        </span>
                        <input
                          type="text"
                          spellCheck={false}
                          value={mbAppId}
                          onChange={(e) => setMbAppId(e.target.value)}
                          placeholder="Optional app ID"
                          className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                        />
                      </label>

                      <label className="block space-y-1">
                        <span className="text-[12px] font-medium text-[#fafafa]">
                          Region{" "}
                          <span className="text-[11px] font-normal text-[#71717a]">
                            (<code className="font-mono">region</code> header)
                          </span>
                        </span>
                        <input
                          type="text"
                          spellCheck={false}
                          value={mbRegion}
                          onChange={(e) => setMbRegion(e.target.value)}
                          placeholder="e.g. US"
                          className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                        />
                      </label>
                    </div>

                    <label className="block space-y-1">
                      <span className="text-[12px] font-medium text-[#fafafa]">
                        User-Agent{" "}
                        <span className="text-[11px] font-normal text-[#71717a]">(API gateway, optional)</span>
                      </span>
                      <input
                        type="text"
                        spellCheck={false}
                        value={mbUserAgent}
                        onChange={(e) => setMbUserAgent(e.target.value)}
                        placeholder="WinStream/..."
                        className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                      />
                    </label>

                    <label className="block space-y-1">
                      <span className="text-[12px] font-medium text-[#fafafa]">
                        Stream Playback User-Agent{" "}
                        <span className="text-[11px] font-normal text-[#71717a]">(optional)</span>
                      </span>
                      <input
                        type="text"
                        spellCheck={false}
                        value={mbStreamUserAgent}
                        onChange={(e) => setMbStreamUserAgent(e.target.value)}
                        placeholder="ExoPlayerLib/2.19.1"
                        className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                      />
                    </label>

                    <label className="block space-y-1">
                      <span className="text-[12px] font-medium text-[#fafafa]">
                        Stream Referer{" "}
                        <span className="text-[11px] font-normal text-[#71717a]">(optional)</span>
                      </span>
                      <input
                        type="text"
                        spellCheck={false}
                        value={mbReferer}
                        onChange={(e) => setMbReferer(e.target.value)}
                        placeholder="https://example.com/"
                        className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                      />
                    </label>
                  </div>
                )}
              </div>

              {mbError && (
                <div className="break-words [overflow-wrap:anywhere] rounded-lg border border-red-500/35 bg-red-500/10 p-2.5 text-[12px] text-red-300">
                  {mbError}
                </div>
              )}

              <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[#27272a] pt-3">
                <button
                  type="button"
                  disabled={mbClearing || mbSaving}
                  onClick={() => void handleClearMovieBoxConfig()}
                  className="h-9 rounded-lg border border-red-500/35 bg-red-500/10 px-3.5 text-[12px] font-medium text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                >
                  {mbClearing ? "Clearing..." : "Clear Saved Config"}
                </button>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setMbModalOpen(false)}
                    className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#a1a1aa] hover:text-[#fafafa]"
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    disabled={mbSaving || mbClearing}
                    onClick={() => void handleSaveMovieBoxConfig()}
                    className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
                  >
                    {mbSaving ? "Saving..." : "Save"}
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {endpointModalProvider && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label={`Configure ${endpointModalProvider.name}`}
          className="fixed inset-0 z-50 flex items-center justify-center bg-[#09090b]/80 p-4"
          onClick={() => setEndpointModalProvider(null)}
        >
          <div
            className="flex max-h-[90vh] w-full max-w-lg flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between border-b border-[#27272a] px-5 py-3.5">
              <div className="flex min-w-0 items-center gap-2">
                <h2 className="truncate text-[15px] font-semibold text-[#fafafa]">
                  Configure {endpointModalProvider.name}
                </h2>
                {endpointModalProvider.configSource && (
                  <span className="shrink-0 rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1aa]">
                    {endpointModalProvider.configSource}
                  </span>
                )}
              </div>
              <button
                type="button"
                onClick={() => setEndpointModalProvider(null)}
                aria-label="Close endpoint configuration"
                className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="space-y-4 overflow-y-auto p-5">
              <p className="text-[12px] leading-relaxed text-[#a1a1aa]">
                Changes save locally and apply immediately on both Desktop and Android without
                restarting.{" "}
                {endpointModalProvider.id === "bdix-dhakaflix" ||
                endpointModalProvider.id === "bdix-circleftp"
                  ? "Enter BDIX ISP server URL(s); loopback, link-local, and credentialed URLs are blocked."
                  : "Enter a public HTTPS base URL; HTTP, loopback, private LAN, and credentialed URLs are blocked."}
              </p>

              <label className="block space-y-1.5">
                <span className="text-[12px] font-medium text-[#fafafa]">
                  {endpointModalProvider.id === "bdix-dhakaflix"
                    ? "Server URL(s) (comma or newline separated)"
                    : "Base URL"}
                </span>
                {endpointModalProvider.id === "bdix-dhakaflix" ? (
                  <textarea
                    value={endpointUrlInput}
                    onChange={(e) => setEndpointUrlInput(e.target.value)}
                    rows={3}
                    spellCheck={false}
                    placeholder={endpointModalProvider.defaultEndpointUrl ?? "http://172.16.50.7/DHAKA-FLIX-7/"}
                    className="w-full resize-none rounded-lg border border-[#27272a] bg-[#09090b] p-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                  />
                ) : (
                  <input
                    type="url"
                    value={endpointUrlInput}
                    onChange={(e) => setEndpointUrlInput(e.target.value)}
                    spellCheck={false}
                    placeholder={endpointModalProvider.defaultEndpointUrl ?? "https://example.com/"}
                    className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-2.5 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
                  />
                )}
                {endpointModalProvider.defaultEndpointUrl && (
                  <span className="block break-words [overflow-wrap:anywhere] font-mono text-[11px] text-[#71717a]">
                    Default: {endpointModalProvider.defaultEndpointUrl}
                  </span>
                )}
              </label>

              {endpointError && (
                <div className="break-words [overflow-wrap:anywhere] rounded-lg border border-red-500/35 bg-red-500/10 p-2.5 text-[12px] text-red-300">
                  {endpointError}
                </div>
              )}

              <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[#27272a] pt-3">
                <button
                  type="button"
                  disabled={endpointClearing || endpointSaving}
                  onClick={() => void handleClearEndpointConfig()}
                  className="h-9 rounded-lg border border-red-500/35 bg-red-500/10 px-3.5 text-[12px] font-medium text-red-300 hover:bg-red-500/20 disabled:opacity-60"
                >
                  {endpointClearing ? "Resetting..." : "Reset to Default"}
                </button>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setEndpointModalProvider(null)}
                    className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#a1a1aa] hover:text-[#fafafa]"
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    disabled={endpointSaving || endpointClearing}
                    onClick={() => void handleSaveEndpointConfig()}
                    className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
                  >
                    {endpointSaving ? "Saving..." : "Save"}
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {editorOpen && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Edit providers.json"
          className="fixed inset-0 z-50 flex items-center justify-center bg-[#09090b]/80 p-4"
          onClick={() => setEditorOpen(false)}
        >
          <div
            className="flex max-h-[88vh] w-full max-w-2xl flex-col overflow-hidden rounded-xl border border-[#27272a] bg-[#18181b] shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between border-b border-[#27272a] px-5 py-3.5">
              <h2 className="text-[15px] font-semibold text-[#fafafa]">Edit providers.json</h2>
              <button
                type="button"
                onClick={() => setEditorOpen(false)}
                aria-label="Close editor"
                className="flex h-8 w-8 items-center justify-center rounded-lg text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="flex flex-1 flex-col gap-3 overflow-hidden p-4">
              <textarea
                value={editorJson}
                onChange={(e) => setEditorJson(e.target.value)}
                spellCheck={false}
                className="min-h-[300px] flex-1 resize-none rounded-lg border border-[#27272a] bg-[#09090b] p-3 font-mono text-[12px] leading-relaxed text-[#fafafa] focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/35"
              />
              {editorError && (
                <div className="break-words [overflow-wrap:anywhere] rounded-lg border border-red-500/35 bg-red-500/10 p-2.5 text-[12px] text-red-300">
                  {editorError}
                </div>
              )}
              <div className="flex items-center justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setEditorOpen(false)}
                  className="h-9 rounded-lg border border-[#27272a] bg-[#111114] px-4 text-[12px] font-medium text-[#a1a1aa] hover:text-[#fafafa]"
                >
                  Cancel
                </button>
                <button
                  type="button"
                  disabled={savingConfig}
                  onClick={() => void handleSaveEditor()}
                  className="h-9 rounded-lg bg-[#6366f1] px-4 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
                >
                  {savingConfig ? "Saving..." : "Validate & Save"}
                </button>
              </div>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
