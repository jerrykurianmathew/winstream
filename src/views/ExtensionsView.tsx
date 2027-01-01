import {
  Download,
  FolderGit2,
  Globe,
  Loader2,
  Pin,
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
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EmptyState } from "../components/EmptyState";
import {
  areAllVisibleSelected,
  areSomeVisibleSelected,
  pruneSelection,
  toggleRangeSelection,
  toggleSelectAllVisible,
  toggleSelection,
} from "../lib/selection";
import {
  PHISHER_CS3_REPO_URL,
  hasNativeCloudStreamHost,
  isCloudStreamExtension,
} from "../lib/cloudstreamAndroid";
import {
  HOME_PREFS_UPDATED_EVENT,
  clearCachedExtHomeFeeds,
  getHideNsfw,
  getPinnedHomeExtIds,
  setExtensionUpdateCount,
  setHideNsfw as persistHideNsfw,
  togglePinnedHomeExtId,
} from "../lib/homePreferences";
import { useAppStore } from "../store/useAppStore";
import { useSyncStore } from "../store/useSyncStore";
import {
  EXTENSIONS_UPDATED_EVENT,
  extAddRepo,
  extClearDomainOverrides,
  extFetchCatalog,
  extGetDomainOverrides,
  extGetNetworkOverrides,
  extGetPreferences,
  extImportDomainOverridesUrl,
  extInstall,
  extListInstalled,
  extListNuvioHealth,
  extListRepos,
  extRemoveRepo,
  extResetNuvioHealth,
  extRollback,
  extSaveDomainOverrides,
  extSetNetworkOverrides,
  extSetPreference,
  extTestNuvioPlugins,
  extTestRepo,
  extToggleEnabled,
  extToggleRepo,
  extUninstall,
  isNuvioExtension,
  notifyExtensionsUpdated,
  type ExtCatalogEntry,
  type ExtDomainOverrides,
  type ExtInstalledEntry,
  type ExtPrefEntry,
  type ExtRepo,
  type NuvioPluginHealthEntry,
  type NuvioPluginTestResult,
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
  const { syncedExtensionEntries } = useSyncStore();

  const [tab, setTab] = useState<"installed" | "available">("installed");
  const [repos, setRepos] = useState<ExtRepo[]>([]);
  const [installed, setInstalled] = useState<ExtInstalledEntry[]>([]);
  const [catalog, setCatalog] = useState<ExtCatalogEntry[]>([]);
  const [repoInput, setRepoInput] = useState("");
  const [hideNsfw, setHideNsfw] = useState<boolean>(() => getHideNsfw());
  const [pinnedHomeExtIds, setPinnedHomeExtIds] = useState<string[]>(() => getPinnedHomeExtIds());
  useEffect(() => {
    const syncPrefs = () => {
      setHideNsfw(getHideNsfw());
      setPinnedHomeExtIds(getPinnedHomeExtIds());
    };
    window.addEventListener(HOME_PREFS_UPDATED_EVENT, syncPrefs);
    return () => window.removeEventListener(HOME_PREFS_UPDATED_EVENT, syncPrefs);
  }, []);
  const [catalogQuery, setCatalogQuery] = useState("");
  const [installedQuery, setInstalledQuery] = useState("");
  const [catalogKindFilter, setCatalogKindFilter] = useState<
    "all" | "mangayomi" | "nuvio" | "cloudstream"
  >("all");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const lastAnchorIdRef = useRef<string | null>(null);
  const selectAllRef = useRef<HTMLInputElement | null>(null);
  const lastRepoUrlsKeyRef = useRef<string>("");
  const [bulkProgress, setBulkProgress] = useState<{
    action: string;
    done: number;
    total: number;
  } | null>(null);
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
  const [busyRepoUrl, setBusyRepoUrl] = useState<string | null>(null);
  const [repoTestBadge, setRepoTestBadge] = useState<Record<string, { ok: boolean; label: string }>>({});
  const [nuvioHealthMap, setNuvioHealthMap] = useState<Record<string, NuvioPluginHealthEntry>>({});
  const [testingNuvio, setTestingNuvio] = useState(false);
  const [nuvioTestResults, setNuvioTestResults] = useState<Record<string, NuvioPluginTestResult>>({});
  const [domainOverrides, setDomainOverrides] = useState<ExtDomainOverrides>({ domains: {} });
  const [domainsPanelOpen, setDomainsPanelOpen] = useState(false);
  const [domainUrlInput, setDomainUrlInput] = useState("");
  const [domainTextInput, setDomainTextInput] = useState("");
  const [savingDomains, setSavingDomains] = useState(false);

  const loadLocal = useCallback(async () => {
    try {
      const [repoList, instList, healthList, overrides] = await Promise.all([
        extListRepos(),
        extListInstalled(),
        extListNuvioHealth().catch(() => [] as NuvioPluginHealthEntry[]),
        extGetDomainOverrides().catch(() => ({ domains: {} }) as ExtDomainOverrides),
      ]);
      setRepos(repoList);
      lastRepoUrlsKeyRef.current = repoList
        .map((r) => r.url.trim().toLowerCase())
        .sort()
        .join("|");
      setInstalled(instList);
      const nextHealth: Record<string, NuvioPluginHealthEntry> = {};
      for (const h of healthList) {
        nextHealth[h.id] = h;
      }
      setNuvioHealthMap(nextHealth);
      setDomainOverrides(overrides);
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
      const updatedRepos = await extListRepos().catch(() => null);
      if (updatedRepos) {
        setRepos(updatedRepos);
        lastRepoUrlsKeyRef.current = updatedRepos
          .map((r) => r.url.trim().toLowerCase())
          .sort()
          .join("|");
      }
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

  useEffect(() => {
    const onExtensionsUpdated = () => {
      const prevKey = lastRepoUrlsKeyRef.current;
      void loadLocal().then(({ repoList }) => {
        const nextKey = repoList
          .map((r) => r.url.trim().toLowerCase())
          .sort()
          .join("|");
        if (nextKey !== prevKey && repoList.length > 0) {
          void refreshCatalog();
        }
      });
    };
    window.addEventListener(EXTENSIONS_UPDATED_EVENT, onExtensionsUpdated);
    return () => window.removeEventListener(EXTENSIONS_UPDATED_EVENT, onExtensionsUpdated);
  }, [loadLocal, refreshCatalog]);

  const updatableEntries = useMemo(
    () => catalog.filter((entry) => entry.installed && entry.updateAvailable),
    [catalog]
  );

  useEffect(() => {
    setExtensionUpdateCount(updatableEntries.length);
  }, [updatableEntries.length]);

  const missingSyncedPlugins = useMemo(() => {
    if (syncedExtensionEntries.length === 0) return [];
    const installedIds = new Set(installed.map((e) => e.id));
    const catalogIds = new Set(catalog.map((c) => c.id));
    return syncedExtensionEntries.filter(
      (s) => !installedIds.has(s.id) && (catalog.length === 0 || catalogIds.has(s.id))
    );
  }, [catalog, installed, syncedExtensionEntries]);

  const hasMultipleCatalogKinds = useMemo(() => {
    let hasNuvio = false;
    let hasMangayomi = false;
    let hasCloudStream = false;
    for (const entry of catalog) {
      if (isCloudStreamExtension(entry)) hasCloudStream = true;
      else if (isNuvioExtension(entry)) hasNuvio = true;
      else hasMangayomi = true;
      if ((hasNuvio ? 1 : 0) + (hasMangayomi ? 1 : 0) + (hasCloudStream ? 1 : 0) >= 2) {
        return true;
      }
    }
    return false;
  }, [catalog]);

  const visibleCatalog = useMemo(() => {
    const q = catalogQuery.trim().toLowerCase();
    return catalog.filter((entry) => {
      if (hideNsfw && entry.isNsfw) return false;
      if (catalogKindFilter === "cloudstream" && !isCloudStreamExtension(entry)) return false;
      if (catalogKindFilter === "nuvio" && !isNuvioExtension(entry)) return false;
      if (
        catalogKindFilter === "mangayomi" &&
        (isNuvioExtension(entry) || isCloudStreamExtension(entry))
      ) {
        return false;
      }
      if (!q) return true;
      return (
        entry.name.toLowerCase().includes(q) ||
        entry.lang.toLowerCase().includes(q) ||
        (entry.description ?? "").toLowerCase().includes(q) ||
        (entry.baseUrl ?? "").toLowerCase().includes(q)
      );
    });
  }, [catalog, hideNsfw, catalogKindFilter, catalogQuery]);

  const visibleInstalled = useMemo(() => {
    const q = installedQuery.trim().toLowerCase();
    if (!q) return installed;
    return installed.filter(
      (entry) =>
        entry.name.toLowerCase().includes(q) ||
        entry.lang.toLowerCase().includes(q) ||
        (entry.description ?? "").toLowerCase().includes(q) ||
        (entry.baseUrl ?? "").toLowerCase().includes(q)
    );
  }, [installed, installedQuery]);

  const enabledNuvioCount = useMemo(
    () => installed.filter((e) => e.enabled !== false && isNuvioExtension(e)).length,
    [installed]
  );

  const installedNuvioCount = useMemo(
    () => installed.filter((e) => isNuvioExtension(e)).length,
    [installed]
  );

  const disabledNuvioEntries = useMemo(
    () => installed.filter((e) => e.enabled === false && isNuvioExtension(e)),
    [installed]
  );

  const nuvioHealthCounts = useMemo(() => {
    let working = 0;
    let failing = 0;
    for (const ext of installed) {
      if (!isNuvioExtension(ext)) continue;
      const live = nuvioTestResults[ext.id];
      const persisted = nuvioHealthMap[ext.id];
      if (live) {
        if (live.status === "working") working += 1;
        else if (
          live.status === "blocked" ||
          live.status === "error" ||
          live.status === "timeout" ||
          live.status === "mismatch"
        ) {
          failing += 1;
        }
      } else if (persisted) {
        if (persisted.successes > 0 && persisted.consecutiveFailures === 0) working += 1;
        else if (persisted.consecutiveFailures > 0) failing += 1;
      }
    }
    return { working, failing };
  }, [installed, nuvioHealthMap, nuvioTestResults]);

  const failingEnabledNuvioEntries = useMemo(
    () =>
      installed.filter((ext) => {
        if (ext.enabled === false || !isNuvioExtension(ext)) return false;
        const live = nuvioTestResults[ext.id];
        if (live) {
          return (
            live.status === "blocked" ||
            live.status === "error" ||
            live.status === "timeout" ||
            live.status === "mismatch"
          );
        }
        const persisted = nuvioHealthMap[ext.id];
        return Boolean(persisted && persisted.consecutiveFailures > 0);
      }),
    [installed, nuvioHealthMap, nuvioTestResults]
  );

  const emptyEnabledNuvioEntries = useMemo(
    () =>
      installed.filter((ext) => {
        if (ext.enabled === false || !isNuvioExtension(ext)) return false;
        const live = nuvioTestResults[ext.id];
        if (live) {
          return live.status === "empty";
        }
        const persisted = nuvioHealthMap[ext.id];
        return Boolean(
          persisted &&
            persisted.successes === 0 &&
            persisted.attempts >= 3 &&
            persisted.consecutiveFailures === 0 &&
            persisted.lastStatus === "empty"
        );
      }),
    [installed, nuvioHealthMap, nuvioTestResults]
  );

  const handleDisableEmptyNuvio = useCallback(async () => {
    if (emptyEnabledNuvioEntries.length === 0 || bulkProgress || testingNuvio) return;
    setBulkProgress({
      action: "Disabling empty",
      done: 0,
      total: emptyEnabledNuvioEntries.length,
    });
    let disabledCount = 0;
    try {
      for (let i = 0; i < emptyEnabledNuvioEntries.length; i++) {
        const entry = emptyEnabledNuvioEntries[i];
        if (!entry) continue;
        try {
          await extToggleEnabled(entry.id, false);
          disabledCount += 1;
        } catch {
          // Continue disabling remaining empty plugins
        }
        setBulkProgress({
          action: "Disabling empty",
          done: i + 1,
          total: emptyEnabledNuvioEntries.length,
        });
      }
      await loadLocal();
      notifyExtensionsUpdated();
      pushToast("success", `Disabled ${disabledCount} empty Nuvio plugin(s)`);
    } finally {
      setBulkProgress(null);
    }
  }, [bulkProgress, emptyEnabledNuvioEntries, loadLocal, pushToast, testingNuvio]);

  const handleTestNuvioPlugins = useCallback(async () => {
    if (testingNuvio || bulkProgress) return;
    setTestingNuvio(true);
    setErrorMsg(null);
    try {
      const results = await extTestNuvioPlugins();
      const map: Record<string, NuvioPluginTestResult> = {};
      let working = 0;
      let blocked = 0;
      let empty = 0;
      for (const r of results) {
        map[r.id] = r;
        if (r.status === "working") working += 1;
        else if (r.status === "empty") empty += 1;
        else blocked += 1;
      }
      setNuvioTestResults(map);
      await loadLocal();
      pushToast(
        working > 0 ? "success" : "info",
        `Tested ${results.length} Nuvio plugin(s)`,
        `${working} working · ${blocked} failing/blocked · ${empty} empty`
      );
    } catch (err: unknown) {
      pushToast("error", "Plugin test failed", err instanceof Error ? err.message : String(err));
    } finally {
      setTestingNuvio(false);
    }
  }, [bulkProgress, loadLocal, pushToast, testingNuvio]);

  const handleDisableFailingNuvio = useCallback(async () => {
    if (failingEnabledNuvioEntries.length === 0 || bulkProgress || testingNuvio) return;
    setBulkProgress({
      action: "Disabling failing",
      done: 0,
      total: failingEnabledNuvioEntries.length,
    });
    let disabledCount = 0;
    try {
      for (let i = 0; i < failingEnabledNuvioEntries.length; i++) {
        const entry = failingEnabledNuvioEntries[i];
        if (!entry) continue;
        try {
          await extToggleEnabled(entry.id, false);
          disabledCount += 1;
        } catch {
          // Continue disabling remaining failing plugins
        }
        setBulkProgress({
          action: "Disabling failing",
          done: i + 1,
          total: failingEnabledNuvioEntries.length,
        });
      }
      await loadLocal();
      notifyExtensionsUpdated();
      pushToast("success", `Disabled ${disabledCount} failing Nuvio plugin(s)`);
    } finally {
      setBulkProgress(null);
    }
  }, [bulkProgress, failingEnabledNuvioEntries, loadLocal, pushToast, testingNuvio]);

  const domainOverrideCount = useMemo(
    () => Object.keys(domainOverrides.domains ?? {}).length,
    [domainOverrides]
  );

  const handleToggleDomainsPanel = () => {
    setDomainsPanelOpen((prev) => {
      const nextOpen = !prev;
      if (nextOpen) {
        setDomainUrlInput(domainOverrides.sourceUrl ?? "");
        const count = Object.keys(domainOverrides.domains ?? {}).length;
        setDomainTextInput(
          count > 0 ? JSON.stringify(domainOverrides.domains, null, 2) : ""
        );
      }
      return nextOpen;
    });
  };

  const handleSaveDomainOverrides = async () => {
    if (savingDomains) return;
    setSavingDomains(true);
    setErrorMsg(null);
    try {
      const saved = await extSaveDomainOverrides(
        domainTextInput,
        domainUrlInput.trim() || null
      );
      const count = Object.keys(saved.domains ?? {}).length;
      setDomainOverrides(saved);
      setDomainTextInput(count > 0 ? JSON.stringify(saved.domains, null, 2) : "");
      setNuvioTestResults({});
      await loadLocal();
      notifyExtensionsUpdated();
      pushToast("success", `Applied ${count} domain override(s) — health reset`);
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      pushToast("error", "Failed to save domain overrides", msg);
    } finally {
      setSavingDomains(false);
    }
  };

  const handleImportDomainOverridesUrl = async (e: React.FormEvent) => {
    e.preventDefault();
    const url = domainUrlInput.trim();
    if (!url || savingDomains) return;
    setSavingDomains(true);
    setErrorMsg(null);
    try {
      const saved = await extImportDomainOverridesUrl(url);
      const count = Object.keys(saved.domains ?? {}).length;
      setDomainOverrides(saved);
      setDomainUrlInput(saved.sourceUrl ?? url);
      setDomainTextInput(count > 0 ? JSON.stringify(saved.domains, null, 2) : "");
      setNuvioTestResults({});
      await loadLocal();
      notifyExtensionsUpdated();
      pushToast("success", `Applied ${count} domain override(s) — health reset`);
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      pushToast("error", "Failed to import domains", msg);
    } finally {
      setSavingDomains(false);
    }
  };

  const handleClearDomainOverrides = async () => {
    if (savingDomains) return;
    setSavingDomains(true);
    setErrorMsg(null);
    try {
      const cleared = await extClearDomainOverrides();
      setDomainOverrides(cleared);
      setDomainUrlInput("");
      setDomainTextInput("");
      setNuvioTestResults({});
      await loadLocal();
      notifyExtensionsUpdated();
      pushToast("info", "Cleared all domain overrides");
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      pushToast("error", "Failed to clear domain overrides", msg);
    } finally {
      setSavingDomains(false);
    }
  };

  const handleResetNuvioHealth = useCallback(async () => {
    try {
      await extResetNuvioHealth();
      setNuvioTestResults({});
      setNuvioHealthMap({});
      pushToast("success", "Nuvio plugin health history reset");
    } catch (err: unknown) {
      pushToast("error", "Reset failed", err instanceof Error ? err.message : String(err));
    }
  }, [pushToast]);

  const activeValidIds = useMemo(
    () => (tab === "available" ? catalog.map((e) => e.id) : installed.map((e) => e.id)),
    [tab, catalog, installed]
  );

  const effectiveSelectedIds = useMemo(
    () => pruneSelection(selectedIds, activeValidIds),
    [selectedIds, activeValidIds]
  );

  const activeVisibleIds = useMemo(
    () =>
      tab === "available"
        ? visibleCatalog.map((e) => e.id)
        : visibleInstalled.map((e) => e.id),
    [tab, visibleCatalog, visibleInstalled]
  );

  const allVisibleSelected = useMemo(
    () => areAllVisibleSelected(effectiveSelectedIds, activeVisibleIds),
    [effectiveSelectedIds, activeVisibleIds]
  );
  const someVisibleSelected = useMemo(
    () => areSomeVisibleSelected(effectiveSelectedIds, activeVisibleIds),
    [effectiveSelectedIds, activeVisibleIds]
  );

  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate = someVisibleSelected;
    }
  }, [someVisibleSelected]);

  const switchTab = (next: "installed" | "available") => {
    if (next !== tab) {
      setTab(next);
      setSelectedIds(new Set());
      lastAnchorIdRef.current = null;
    }
  };

  const handleToggleItemSelect = (id: string, shiftKey: boolean) => {
    setSelectedIds((prev) => {
      const clean = pruneSelection(prev, activeValidIds);
      return shiftKey
        ? toggleRangeSelection(clean, activeVisibleIds, lastAnchorIdRef.current, id)
        : toggleSelection(clean, id);
    });
    lastAnchorIdRef.current = id;
  };

  const handleToggleSelectAll = () => {
    setSelectedIds((prev) =>
      toggleSelectAllVisible(pruneSelection(prev, activeValidIds), activeVisibleIds)
    );
  };

  const clearSelection = () => {
    setSelectedIds(new Set());
    lastAnchorIdRef.current = null;
  };

  const selectedCatalogEntries = useMemo(
    () =>
      tab === "available"
        ? catalog.filter((entry) => effectiveSelectedIds.has(entry.id))
        : [],
    [tab, catalog, effectiveSelectedIds]
  );

  const selectedInstallableCatalog = useMemo(
    () => selectedCatalogEntries.filter((entry) => !entry.installed || entry.updateAvailable),
    [selectedCatalogEntries]
  );
  const selectedHasUpdatesCatalog = useMemo(
    () => selectedInstallableCatalog.some((entry) => entry.updateAvailable),
    [selectedInstallableCatalog]
  );
  const selectedInstalledCatalog = useMemo(
    () => selectedCatalogEntries.filter((entry) => entry.installed),
    [selectedCatalogEntries]
  );

  const selectedInstalledEntries = useMemo(
    () =>
      tab === "installed"
        ? installed.filter((entry) => effectiveSelectedIds.has(entry.id))
        : [],
    [tab, installed, effectiveSelectedIds]
  );
  const selectedDisabledEntries = useMemo(
    () => selectedInstalledEntries.filter((entry) => entry.enabled === false),
    [selectedInstalledEntries]
  );
  const selectedEnabledEntries = useMemo(
    () => selectedInstalledEntries.filter((entry) => entry.enabled !== false),
    [selectedInstalledEntries]
  );
  const selectedUpdatableEntries = useMemo(
    () =>
      selectedInstalledEntries.filter((ext) =>
        catalog.some((c) => c.id === ext.id && c.updateAvailable)
      ),
    [selectedInstalledEntries, catalog]
  );

  const isBulkBusy = bulkProgress !== null || updatingAll;

  const handleBulkInstall = async (targets: Array<{ id: string; name: string }>, verb = "Installing") => {
    if (targets.length === 0 || isBulkBusy) return;
    setErrorMsg(null);
    setBulkProgress({ action: verb, done: 0, total: targets.length });
    let okCount = 0;
    let failCount = 0;
    const succeededIds = new Set<string>();
    for (let i = 0; i < targets.length; i += 1) {
      const target = targets[i];
      if (!target) continue;
      try {
        await extInstall(target.id);
        succeededIds.add(target.id);
        okCount += 1;
      } catch {
        failCount += 1;
      }
      setBulkProgress({ action: verb, done: i + 1, total: targets.length });
    }
    await loadLocal();
    if (succeededIds.size > 0) {
      setCatalog((prev) =>
        prev.map((item) =>
          succeededIds.has(item.id)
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
    }
    setBulkProgress(null);
    clearSelection();
    pushToast(
      failCount === 0 ? "success" : okCount > 0 ? "info" : "error",
      `${verb === "Updating" ? "Updated" : "Installed"} ${okCount}/${targets.length} plugin(s)`,
      failCount > 0 ? `${failCount} failed.` : undefined
    );
  };

  const handleBulkUninstall = async (targets: Array<{ id: string; name: string }>) => {
    if (targets.length === 0 || isBulkBusy) return;
    setErrorMsg(null);
    setBulkProgress({ action: "Uninstalling", done: 0, total: targets.length });
    let okCount = 0;
    let failCount = 0;
    const removedIds = new Set<string>();
    for (let i = 0; i < targets.length; i += 1) {
      const target = targets[i];
      if (!target) continue;
      try {
        await extUninstall(target.id);
        removedIds.add(target.id);
        okCount += 1;
      } catch {
        failCount += 1;
      }
      setBulkProgress({ action: "Uninstalling", done: i + 1, total: targets.length });
    }
    await loadLocal();
    if (removedIds.size > 0) {
      setCatalog((prev) =>
        prev.map((item) =>
          removedIds.has(item.id)
            ? { ...item, installed: false, installedVersion: null, updateAvailable: false }
            : item
        )
      );
      notifyExtensionsUpdated();
    }
    setBulkProgress(null);
    clearSelection();
    pushToast(
      failCount === 0 ? "info" : "error",
      `Uninstalled ${okCount}/${targets.length} plugin(s)`,
      failCount > 0 ? `${failCount} failed.` : undefined
    );
  };

  const handleBulkToggleEnabled = async (
    targets: ExtInstalledEntry[],
    nextEnabled: boolean
  ) => {
    if (targets.length === 0 || isBulkBusy) return;
    const verb = nextEnabled ? "Enabling" : "Disabling";
    setErrorMsg(null);
    setBulkProgress({ action: verb, done: 0, total: targets.length });
    let okCount = 0;
    let failCount = 0;
    for (let i = 0; i < targets.length; i += 1) {
      const target = targets[i];
      if (!target) continue;
      try {
        await extToggleEnabled(target.id, nextEnabled);
        okCount += 1;
      } catch {
        failCount += 1;
      }
      setBulkProgress({ action: verb, done: i + 1, total: targets.length });
    }
    await loadLocal();
    if (okCount > 0) {
      notifyExtensionsUpdated();
    }
    setBulkProgress(null);
    clearSelection();
    pushToast(
      failCount === 0 ? "success" : "error",
      `${nextEnabled ? "Enabled" : "Disabled"} ${okCount}/${targets.length} plugin(s)`,
      failCount > 0 ? `${failCount} failed.` : undefined
    );
  };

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

  const handleToggleRepo = async (repo: ExtRepo) => {
    const nextEnabled = repo.enabled === false;
    setBusyRepoUrl(repo.url);
    setErrorMsg(null);
    try {
      await extToggleRepo(repo.url, nextEnabled);
      await loadLocal();
      clearCachedExtHomeFeeds();
      if (nextEnabled) {
        await refreshCatalog();
      } else {
        setCatalog((prev) =>
          prev.filter((item) => item.repoUrl.trim().toLowerCase() !== repo.url.trim().toLowerCase())
        );
      }
      notifyExtensionsUpdated();
      pushToast(
        "info",
        nextEnabled ? `Enabled repo ${repo.name}` : `Disabled repo ${repo.name}`
      );
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      pushToast("error", "Repo toggle failed", msg);
    } finally {
      setBusyRepoUrl(null);
    }
  };

  const handleRemoveRepo = async (url: string) => {
    setErrorMsg(null);
    try {
      await extRemoveRepo(url);
      await loadLocal();
      clearCachedExtHomeFeeds();
      setCatalog((prev) =>
        prev.filter((item) => item.repoUrl.trim().toLowerCase() !== url.trim().toLowerCase())
      );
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
    <section aria-labelledby="extensions-heading" className="space-y-5">
      {/* Unified Sources Switcher */}
      <div
        role="tablist"
        aria-label="Source management views"
        className="inline-flex max-w-full flex-wrap items-center gap-1 rounded-xl border border-[#27272a] bg-[#111114] p-1"
      >
        <button
          type="button"
          role="tab"
          aria-selected={true}
          className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[12px] font-semibold text-white"
        >
          <Puzzle className="h-3.5 w-3.5" />
          <span>{hasNativeCloudStreamHost() ? "Extensions (CS3 & JS)" : "JS Extensions"}</span>
          {updatableEntries.length > 0 && (
            <span className="rounded-full bg-white/20 px-1.5 py-0.5 text-[10px] font-bold text-white tabular-nums">
              {updatableEntries.length}
            </span>
          )}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={false}
          onClick={() => setActiveView("plugins")}
          className="inline-flex h-8 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium text-[#a1a1aa] transition-colors hover:bg-[#18181b] hover:text-[#fafafa]"
        >
          <FolderGit2 className="h-3.5 w-3.5 text-indigo-400" />
          <span>Addons &amp; API Providers</span>
        </button>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 id="extensions-heading" className="text-[20px] font-semibold text-[#fafafa]">
            Extensions
          </h1>
          <p className="mt-0.5 text-[12px] text-[#a1a1aa]">
            {hasNativeCloudStreamHost()
              ? "Mangayomi, Nuvio JS & CloudStream (.cs3) extension repositories"
              : "Mangayomi & Nuvio JavaScript repositories executed locally in a QuickJS sandbox"}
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
            onClick={handleToggleDomainsPanel}
            className={`inline-flex h-9 items-center gap-1.5 rounded-lg border px-3.5 text-[12px] font-medium transition-colors ${
              domainsPanelOpen || domainOverrideCount > 0
                ? "border-emerald-500/40 bg-emerald-500/15 text-emerald-200 hover:bg-emerald-500/25"
                : "border-[#27272a] bg-[#18181b] text-[#fafafa] hover:bg-[#1f1f23]"
            }`}
          >
            <Globe className="h-3.5 w-3.5" />
            <span>
              {domainOverrideCount > 0
                ? `Domains (${domainOverrideCount})`
                : "Domain Overrides"}
            </span>
          </button>
          <button
            type="button"
            disabled={loadingCatalog || repos.every((r) => r.enabled === false)}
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

      {/* Synced Plugins from Other Devices Banner */}
      {missingSyncedPlugins.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-indigo-500/35 bg-indigo-500/10 px-4 py-3">
          <div className="min-w-0">
            <p className="text-[13px] font-semibold text-[#fafafa]">
              {missingSyncedPlugins.length} synced plugin
              {missingSyncedPlugins.length === 1 ? "" : "s"} available from your profile
            </p>
            <p className="truncate text-[11px] text-indigo-200/80">
              {missingSyncedPlugins
                .slice(0, 4)
                .map((p) => p.name)
                .join(", ")}
              {missingSyncedPlugins.length > 4
                ? ` +${missingSyncedPlugins.length - 4} more`
                : ""}
            </p>
          </div>
          <button
            type="button"
            disabled={isBulkBusy}
            onClick={() =>
              void handleBulkInstall(
                missingSyncedPlugins.map((p) => ({ id: p.id, name: p.name })),
                "Installing"
              )
            }
            className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
          >
            <Download className="h-3.5 w-3.5" />
            <span>Install All ({missingSyncedPlugins.length})</span>
          </button>
        </div>
      )}

      {/* Repositories section */}
      <div className="space-y-3 rounded-xl border border-[#27272a] bg-[#18181b] p-4">
        <h2 className="text-[13px] font-semibold text-[#fafafa]">Repositories</h2>
        <form onSubmit={(e) => void handleAddRepo(e)} className="flex flex-wrap gap-2">
          <input
            type="url"
            value={repoInput}
            onChange={(e) => setRepoInput(e.target.value)}
            placeholder={
              hasNativeCloudStreamHost()
                ? "Mangayomi (anime_index.json), Nuvio (manifest.json), or CloudStream (repo.json) URL"
                : "Mangayomi (anime_index.json) or Nuvio (manifest.json) repository URL"
            }
            aria-label="Mangayomi anime_index.json or Nuvio manifest.json repository URL"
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
          {hasNativeCloudStreamHost() && (
            <button
              type="button"
              onClick={() => setRepoInput(PHISHER_CS3_REPO_URL)}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-amber-500/35 bg-amber-500/10 px-3 text-[12px] font-semibold text-amber-200 hover:bg-amber-500/20"
            >
              <span>Phisher Repo (CS3)</span>
            </button>
          )}
        </form>

        {repos.length > 0 && (
          <div className="space-y-1.5 pt-1">
            {repos.map((repo) => {
              const badge = repoTestBadge[repo.url];
              const isEnabled = repo.enabled !== false;
              const isRepoBusy = busyRepoUrl === repo.url;
              return (
                <div
                  key={repo.url}
                  className={`flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[#27272a] bg-[#111114] px-3 py-2 transition-opacity ${
                    isEnabled ? "" : "opacity-70"
                  }`}
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <p className="truncate text-[12px] font-semibold text-[#fafafa]">{repo.name}</p>
                      {!isEnabled && (
                        <span className="rounded border border-[#3f3f46] bg-[#18181b] px-1.5 py-0.5 text-[10px] font-medium text-[#a1a1aa]">
                          Disabled
                        </span>
                      )}
                      {typeof repo.extensionCount === "number" && repo.extensionCount > 0 && (
                        <span className="rounded border border-[#27272a] bg-[#18181b] px-1.5 py-0.5 text-[10px] text-[#a1a1aa] tabular-nums">
                          {repo.extensionCount} entries
                        </span>
                      )}
                      {repo.lastError && isEnabled && (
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
                      disabled={isRepoBusy}
                      aria-pressed={isEnabled}
                      onClick={() => void handleToggleRepo(repo)}
                      aria-label={isEnabled ? `Disable ${repo.name}` : `Enable ${repo.name}`}
                      title={isEnabled ? "Disable repository" : "Enable repository"}
                      className={`inline-flex h-8 items-center gap-1 rounded border px-2 text-[11px] font-medium transition-colors disabled:opacity-50 sm:h-7 ${
                        isEnabled
                          ? "border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:border-amber-500/40 hover:text-amber-300"
                          : "border-emerald-500/35 bg-emerald-500/15 text-emerald-200 hover:bg-emerald-500/25"
                      }`}
                    >
                      {isRepoBusy ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <Power className="h-3 w-3" />
                      )}
                      <span>{isEnabled ? "Disable" : "Enable"}</span>
                    </button>
                    <button
                      type="button"
                      disabled={testingRepoUrl === repo.url}
                      onClick={() => void handleTestRepo(repo.url)}
                      aria-label={`Test ${repo.name}`}
                      title="Test connection"
                      className="inline-flex h-8 items-center gap-1 rounded border border-[#27272a] bg-[#18181b] px-2 text-[11px] text-[#a1a1aa] hover:text-[#fafafa] disabled:opacity-50 sm:h-7"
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
                      className="flex h-8 w-8 items-center justify-center rounded text-[#71717a] hover:bg-rose-500/15 hover:text-rose-400 sm:h-7 sm:w-7"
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

      {domainsPanelOpen && (
        <div className="space-y-3 rounded-xl border border-emerald-500/25 bg-[#18181b] p-4">
          <div className="flex flex-wrap items-start justify-between gap-2">
            <div>
              <h2 className="text-[13px] font-semibold text-[#fafafa]">
                Domain Overrides (Mirror Map)
              </h2>
              <p className="mt-0.5 text-[11px] text-[#a1a1aa]">
                Rewrite outdated plugin domains at runtime without editing scripts. Paste a
                JSON/key-value map or fetch a remote domains.json URL.
              </p>
            </div>
            <button
              type="button"
              onClick={() => setDomainsPanelOpen(false)}
              aria-label="Close domain overrides"
              className="flex h-7 w-7 items-center justify-center rounded text-[#71717a] hover:bg-[#27272a] hover:text-[#fafafa]"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>

          <form
            onSubmit={(e) => void handleImportDomainOverridesUrl(e)}
            className="flex flex-wrap gap-2"
          >
            <input
              type="url"
              value={domainUrlInput}
              onChange={(e) => setDomainUrlInput(e.target.value)}
              placeholder="https://example.com/domains.json"
              aria-label="Remote domains.json URL"
              className="h-9 min-w-[240px] flex-1 rounded-lg border border-[#27272a] bg-[#09090b] px-3 font-mono text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-emerald-500 focus:outline-none"
            />
            <button
              type="submit"
              disabled={savingDomains || !domainUrlInput.trim()}
              className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-emerald-500/40 bg-emerald-500/15 px-3.5 text-[12px] font-semibold text-emerald-200 hover:bg-emerald-500/25 disabled:opacity-50"
            >
              {savingDomains && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>Fetch &amp; Apply</span>
            </button>
          </form>

          <div className="space-y-2">
            <textarea
              rows={6}
              value={domainTextInput}
              onChange={(e) => setDomainTextInput(e.target.value)}
              placeholder={'"plugin-key": "https://mirror.example.com",\n"another-key": "https://new1.example.org"'}
              aria-label="Domain overrides JSON or key-value map"
              className="w-full rounded-lg border border-[#27272a] bg-[#09090b] p-3 font-mono text-[11px] leading-relaxed text-[#fafafa] placeholder:text-[#52525b] focus:border-emerald-500 focus:outline-none"
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  disabled={savingDomains}
                  onClick={() => void handleSaveDomainOverrides()}
                  className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3.5 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
                >
                  {savingDomains && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  <span>Apply Domains</span>
                </button>
                {domainOverrideCount > 0 && (
                  <button
                    type="button"
                    disabled={savingDomains}
                    onClick={() => void handleClearDomainOverrides()}
                    className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    <span>Clear All</span>
                  </button>
                )}
              </div>
              <span className="text-[11px] text-[#a1a1aa] tabular-nums">
                {domainOverrideCount > 0
                  ? `${domainOverrideCount} active override(s)`
                  : "No active overrides"}
              </span>
            </div>
          </div>
        </div>
      )}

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
            onClick={() => switchTab("installed")}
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
            onClick={() => switchTab("available")}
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
            onChange={(e) => {
              const checked = e.target.checked;
              setHideNsfw(checked);
              persistHideNsfw(checked);
            }}
            className="h-4 w-4 accent-indigo-500"
          />
          <span>Hide NSFW</span>
        </label>
      </div>

      {tab === "installed" && installed.length > 4 && (
        <div className="relative">
          <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[#71717a]" />
          <input
            type="search"
            value={installedQuery}
            onChange={(e) => setInstalledQuery(e.target.value)}
            placeholder="Filter installed plugins by name, language, or description..."
            aria-label="Filter installed extensions"
            className="h-9 w-full rounded-lg border border-[#27272a] bg-[#111114] pl-8 pr-8 text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
          />
          {installedQuery && (
            <button
              type="button"
              onClick={() => setInstalledQuery("")}
              aria-label="Clear installed filter"
              className="absolute right-2 top-1/2 -translate-y-1/2 text-[#71717a] hover:text-[#fafafa]"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      )}

      {tab === "installed" && installedNuvioCount > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-cyan-500/25 bg-cyan-500/10 px-3 py-2 text-[12px] text-cyan-200">
          <div className="min-w-0 flex-1">
            <span>
              {enabledNuvioCount} enabled Nuvio plugin(s)
              {nuvioHealthCounts.working > 0 || nuvioHealthCounts.failing > 0
                ? ` · ${nuvioHealthCounts.working} working · ${nuvioHealthCounts.failing} failing/blocked`
                : " — health is learned and persisted across restarts."}
            </span>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {enabledNuvioCount === 0 && disabledNuvioEntries.length > 0 && (
              <button
                type="button"
                disabled={testingNuvio || isBulkBusy}
                onClick={() => void handleBulkToggleEnabled(disabledNuvioEntries, true)}
                className="inline-flex h-7 items-center gap-1 rounded-md bg-[#6366f1] px-2.5 text-[11px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
              >
                <Power className="h-3 w-3" />
                <span>Enable All Nuvio ({disabledNuvioEntries.length})</span>
              </button>
            )}
            <button
              type="button"
              disabled={testingNuvio || isBulkBusy || enabledNuvioCount === 0}
              onClick={() => void handleTestNuvioPlugins()}
              className="inline-flex h-7 items-center gap-1.5 rounded-md border border-cyan-400/40 bg-cyan-500/20 px-2.5 text-[11px] font-semibold text-cyan-100 hover:bg-cyan-500/30 disabled:opacity-50"
            >
              {testingNuvio ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Wifi className="h-3 w-3" />
              )}
              <span>{testingNuvio ? "Testing..." : "Test Enabled Plugins"}</span>
            </button>
            {failingEnabledNuvioEntries.length > 0 && (
              <button
                type="button"
                disabled={testingNuvio || isBulkBusy}
                onClick={() => void handleDisableFailingNuvio()}
                className="inline-flex h-7 items-center gap-1 rounded-md border border-rose-400/40 bg-rose-500/15 px-2.5 text-[11px] font-semibold text-rose-200 hover:bg-rose-500/25 disabled:opacity-50"
              >
                <Power className="h-3 w-3" />
                <span>Disable Failing ({failingEnabledNuvioEntries.length})</span>
              </button>
            )}
            {emptyEnabledNuvioEntries.length > 0 && (
              <button
                type="button"
                disabled={testingNuvio || isBulkBusy}
                title="Disable plugins that returned no streams across multiple checks (you can re-enable regional plugins anytime)"
                onClick={() => void handleDisableEmptyNuvio()}
                className="inline-flex h-7 items-center gap-1 rounded-md border border-amber-400/35 bg-amber-500/10 px-2.5 text-[11px] font-semibold text-amber-200 hover:bg-amber-500/20 disabled:opacity-50"
              >
                <Power className="h-3 w-3" />
                <span>Disable Empty ({emptyEnabledNuvioEntries.length})</span>
              </button>
            )}
            {(Object.keys(nuvioHealthMap).length > 0 ||
              Object.keys(nuvioTestResults).length > 0) && (
              <button
                type="button"
                disabled={testingNuvio || isBulkBusy}
                onClick={() => void handleResetNuvioHealth()}
                className="inline-flex h-7 items-center rounded-md border border-[#27272a] bg-[#111114] px-2.5 text-[11px] font-medium text-[#a1a1aa] hover:text-[#fafafa] disabled:opacity-50"
              >
                Reset Health
              </button>
            )}
          </div>
        </div>
      )}

      {tab === "available" && catalog.length > 0 && (
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative min-w-[220px] flex-1">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[#71717a]" />
            <input
              type="search"
              value={catalogQuery}
              onChange={(e) => setCatalogQuery(e.target.value)}
              placeholder="Filter available plugins by name, language, or description..."
              aria-label="Filter available extensions"
              className="h-9 w-full rounded-lg border border-[#27272a] bg-[#111114] pl-8 pr-8 text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
            />
            {catalogQuery && (
              <button
                type="button"
                onClick={() => setCatalogQuery("")}
                aria-label="Clear filter"
                className="absolute right-2 top-1/2 -translate-y-1/2 text-[#71717a] hover:text-[#fafafa]"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
          {hasMultipleCatalogKinds && (
            <div className="flex flex-wrap items-center gap-1 rounded-lg border border-[#27272a] bg-[#111114] p-1">
              {(["all", "mangayomi", "nuvio", "cloudstream"] as const).map((kind) => (
                <button
                  key={kind}
                  type="button"
                  onClick={() => setCatalogKindFilter(kind)}
                  className={`h-7 rounded-md px-2.5 text-[11px] font-medium capitalize transition-colors ${
                    catalogKindFilter === kind
                      ? "bg-[#6366f1] text-white"
                      : "text-[#a1a1aa] hover:text-[#fafafa]"
                  }`}
                >
                  {kind === "all" ? "All" : kind === "cloudstream" ? "CS3" : kind}
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      {activeVisibleIds.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-xl border border-[#27272a] bg-[#18181b] px-3 py-2">
          <div className="flex flex-wrap items-center gap-3">
            <label className="flex min-h-[36px] cursor-pointer items-center gap-2 text-[12px] font-medium text-[#fafafa]">
              <input
                ref={selectAllRef}
                type="checkbox"
                checked={allVisibleSelected}
                disabled={isBulkBusy}
                onChange={handleToggleSelectAll}
                className="h-4 w-4 accent-indigo-500 disabled:opacity-50"
              />
              <span>
                {allVisibleSelected
                  ? `Deselect All (${activeVisibleIds.length})`
                  : `Select All (${activeVisibleIds.length})`}
              </span>
            </label>
            {effectiveSelectedIds.size > 0 && (
              <span className="rounded-md bg-indigo-500/15 px-2 py-0.5 text-[11px] font-semibold text-indigo-300 tabular-nums">
                {effectiveSelectedIds.size} selected
              </span>
            )}
            {bulkProgress && (
              <span className="inline-flex items-center gap-1.5 text-[11px] text-[#a1a1aa] tabular-nums">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-indigo-400" />
                <span>
                  {bulkProgress.action} {bulkProgress.done}/{bulkProgress.total}...
                </span>
              </span>
            )}
          </div>

          {effectiveSelectedIds.size > 0 && (
            <div className="flex flex-wrap items-center gap-2">
              {tab === "available" ? (
                <>
                  {selectedInstallableCatalog.length > 0 && (
                    <button
                      type="button"
                      disabled={isBulkBusy}
                      onClick={() =>
                        void handleBulkInstall(selectedInstallableCatalog, "Installing")
                      }
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[11px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
                    >
                      <Download className="h-3.5 w-3.5" />
                      <span>
                        {selectedHasUpdatesCatalog
                          ? `Install / Update Selected (${selectedInstallableCatalog.length})`
                          : `Install Selected (${selectedInstallableCatalog.length})`}
                      </span>
                    </button>
                  )}
                  {selectedInstalledCatalog.length > 0 && (
                    <button
                      type="button"
                      disabled={isBulkBusy}
                      onClick={() => void handleBulkUninstall(selectedInstalledCatalog)}
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 text-[11px] font-semibold text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      <span>Uninstall Selected ({selectedInstalledCatalog.length})</span>
                    </button>
                  )}
                </>
              ) : (
                <>
                  {selectedDisabledEntries.length > 0 && (
                    <button
                      type="button"
                      disabled={isBulkBusy}
                      onClick={() => void handleBulkToggleEnabled(selectedDisabledEntries, true)}
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-emerald-500/35 bg-emerald-500/10 px-3 text-[11px] font-semibold text-emerald-300 hover:bg-emerald-500/20 disabled:opacity-50"
                    >
                      <Power className="h-3.5 w-3.5" />
                      <span>Enable Selected ({selectedDisabledEntries.length})</span>
                    </button>
                  )}
                  {selectedEnabledEntries.length > 0 && (
                    <button
                      type="button"
                      disabled={isBulkBusy}
                      onClick={() => void handleBulkToggleEnabled(selectedEnabledEntries, false)}
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[#3f3f46] bg-[#111114] px-3 text-[11px] font-semibold text-[#e4e4e7] hover:bg-[#1f1f23] disabled:opacity-50"
                    >
                      <Power className="h-3.5 w-3.5" />
                      <span>Disable Selected ({selectedEnabledEntries.length})</span>
                    </button>
                  )}
                  {selectedUpdatableEntries.length > 0 && (
                    <button
                      type="button"
                      disabled={isBulkBusy}
                      onClick={() =>
                        void handleBulkInstall(selectedUpdatableEntries, "Updating")
                      }
                      className="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[#6366f1] px-3 text-[11px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-50"
                    >
                      <Download className="h-3.5 w-3.5" />
                      <span>Update Selected ({selectedUpdatableEntries.length})</span>
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={isBulkBusy}
                    onClick={() => void handleBulkUninstall(selectedInstalledEntries)}
                    className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 text-[11px] font-semibold text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    <span>Uninstall Selected ({selectedInstalledEntries.length})</span>
                  </button>
                </>
              )}
              <button
                type="button"
                disabled={isBulkBusy}
                onClick={clearSelection}
                className="inline-flex h-8 items-center rounded-lg border border-[#27272a] bg-[#111114] px-2.5 text-[11px] font-medium text-[#a1a1aa] hover:text-[#fafafa] disabled:opacity-50"
              >
                Clear
              </button>
            </div>
          )}
        </div>
      )}

      {tab === "installed" ? (
        installed.length === 0 ? (
          <EmptyState
            icon={Puzzle}
            title="No extensions installed"
            description="Add a Mangayomi (anime_index.json) or Nuvio (manifest.json) repository above, then install plugins from the Available tab."
            actionLabel={catalog.length > 0 ? "View Available" : "Use Sample Repo"}
            onAction={() => {
              if (catalog.length > 0) {
                switchTab("available");
              } else {
                setRepoInput(SAMPLE_REPO_URL);
              }
            }}
          />
        ) : visibleInstalled.length === 0 ? (
          <EmptyState
            icon={Puzzle}
            title="No matching installed plugins"
            description="Try clearing your filter to view all installed plugins."
            actionLabel="Clear Filter"
            onAction={() => setInstalledQuery("")}
          />
        ) : (
          <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
            {visibleInstalled.map((ext) => {
              const catMatch = catalog.find((c) => c.id === ext.id);
              const busy = busyExtId === ext.id || isBulkBusy;
              const isNuvio = isNuvioExtension(ext);
              const isCs3 = isCloudStreamExtension(ext);
              const isSelected = effectiveSelectedIds.has(ext.id);
              return (
                <div
                  key={ext.id}
                  className={`card-auto flex flex-wrap items-center gap-3 rounded-xl border p-3.5 transition-colors ${
                    isSelected
                      ? "border-indigo-500/50 bg-indigo-500/[0.06]"
                      : "border-[#27272a] bg-[#18181b]"
                  } ${ext.enabled === false ? "opacity-60" : ""}`}
                >
                  <label className="flex min-h-[44px] min-w-[32px] shrink-0 cursor-pointer items-center justify-center">
                    <input
                      type="checkbox"
                      checked={isSelected}
                      disabled={isBulkBusy}
                      aria-label={`Select ${ext.name}`}
                      onChange={() => {}}
                      onClick={(e) => handleToggleItemSelect(ext.id, e.shiftKey)}
                      className="h-4 w-4 accent-indigo-500 disabled:opacity-50"
                    />
                  </label>
                  <div className="flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-lg border border-[#27272a] bg-[#111114]">
                    <ExtensionIcon src={ext.iconUrl} />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <h3 className="truncate text-[13px] font-semibold text-[#fafafa]">
                        {ext.name}
                      </h3>
                      {isCs3 && (
                        <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
                          CS3
                        </span>
                      )}
                      {isNuvio && (
                        <span className="rounded bg-cyan-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-cyan-300">
                          Nuvio
                        </span>
                      )}
                      <span className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[#a1a1aa]">
                        {ext.lang}
                      </span>
                      <span className="text-[11px] text-[#71717a] tabular-nums">
                        v{ext.version}
                      </span>
                      {isNuvio &&
                        (ext.supportedTypes ?? []).slice(0, 2).map((t) => (
                          <span
                            key={t}
                            className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 text-[10px] uppercase text-[#71717a]"
                          >
                            {t}
                          </span>
                        ))}
                      {isNuvio &&
                        (() => {
                          const live = nuvioTestResults[ext.id];
                          const persisted = nuvioHealthMap[ext.id];
                          if (live) {
                            const cls =
                              live.status === "working"
                                ? "bg-emerald-500/15 text-emerald-300"
                                : live.status === "empty"
                                  ? "bg-amber-500/15 text-amber-300"
                                  : "bg-rose-500/15 text-rose-300";
                            const label =
                              live.status === "working"
                                ? "Working"
                                : live.status === "empty"
                                  ? "Empty"
                                  : live.status === "timeout"
                                    ? "Timeout"
                                    : live.status === "mismatch"
                                      ? "Mismatch"
                                      : "Blocked";
                            return (
                              <span
                                title={live.detail}
                                className={`rounded px-1.5 py-0.5 text-[10px] font-semibold ${cls}`}
                              >
                                {label}
                              </span>
                            );
                          }
                          if (persisted) {
                            if (persisted.successes > 0 && persisted.consecutiveFailures === 0) {
                              return (
                                <span
                                  title={`${persisted.successes} working / ${persisted.attempts} checks`}
                                  className="rounded bg-emerald-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-300"
                                >
                                  Working
                                </span>
                              );
                            }
                            if (persisted.consecutiveFailures > 0) {
                              return (
                                <span
                                  title={`Last status: ${persisted.lastStatus ?? "failed"} (${persisted.consecutiveFailures} failure(s))`}
                                  className="rounded bg-rose-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-rose-300"
                                >
                                  {persisted.lastStatus === "mismatch"
                                    ? "Mismatch"
                                    : persisted.lastStatus === "timeout"
                                      ? "Timeout"
                                      : "Failing"}
                                </span>
                              );
                            }
                          }
                          return null;
                        })()}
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
                    <p className="mt-0.5 truncate text-[11px] text-[#71717a]">
                      {isNuvio
                        ? ext.description || ext.baseUrl || "Nuvio stream resolver"
                        : ext.baseUrl}
                    </p>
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
                    {isCs3 && (ext.supportedTypes?.length ?? 0) > 0 && (
                      <button
                        type="button"
                        onClick={() => {
                          const nowPinned = togglePinnedHomeExtId(ext.id);
                          setPinnedHomeExtIds(getPinnedHomeExtIds());
                          pushToast(
                            "info",
                            nowPinned ? `Pinned ${ext.name} to Home` : `Unpinned ${ext.name} from Home`
                          );
                        }}
                        aria-label={
                          pinnedHomeExtIds.includes(ext.id)
                            ? `Unpin ${ext.name} from Home`
                            : `Pin ${ext.name} to Home`
                        }
                        title={
                          pinnedHomeExtIds.includes(ext.id)
                            ? "Pinned to top of Home feeds — click to unpin"
                            : "Pin this plugin's feeds to top of Home"
                        }
                        className={`flex h-8 w-8 items-center justify-center rounded-lg border transition-colors ${
                          pinnedHomeExtIds.includes(ext.id)
                            ? "border-amber-500/45 bg-amber-500/15 text-amber-300 hover:bg-amber-500/25"
                            : "border-[#27272a] bg-[#111114] text-[#71717a] hover:border-[#3f3f46] hover:text-[#fafafa]"
                        }`}
                      >
                        <Pin className="h-3.5 w-3.5" />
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
                    {isNuvio ? (
                      <span
                        title="Runs automatically when opening titles on Home or Search"
                        className="inline-flex h-8 items-center rounded-lg border border-cyan-500/25 bg-cyan-500/10 px-2.5 text-[11px] font-medium text-cyan-200"
                      >
                        Stream Resolver
                      </span>
                    ) : (
                      <button
                        type="button"
                        onClick={() => handleBrowseExtension(ext.id)}
                        className="inline-flex h-8 items-center gap-1 rounded-lg bg-[#6366f1] px-2.5 text-[11px] font-semibold text-white hover:bg-[#4f46e5]"
                      >
                        <Search className="h-3 w-3" />
                        <span>Browse</span>
                      </button>
                    )}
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
          description="Add a Mangayomi (anime_index.json) or Nuvio (manifest.json) repository above and refresh, or adjust your filters."
        />
      ) : (
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          {visibleCatalog.map((ext) => {
            const busy = busyExtId === ext.id || isBulkBusy;
            const isNuvio = isNuvioExtension(ext);
            const isCs3 = isCloudStreamExtension(ext);
            const isSelected = effectiveSelectedIds.has(ext.id);
            return (
              <div
                key={ext.id}
                className={`card-auto flex items-center gap-3 rounded-xl border p-3.5 transition-colors ${
                  isSelected
                    ? "border-indigo-500/50 bg-indigo-500/[0.06]"
                    : "border-[#27272a] bg-[#18181b]"
                }`}
              >
                <label className="flex min-h-[44px] min-w-[32px] shrink-0 cursor-pointer items-center justify-center">
                  <input
                    type="checkbox"
                    checked={isSelected}
                    disabled={isBulkBusy}
                    aria-label={`Select ${ext.name}`}
                    onChange={() => {}}
                    onClick={(e) => handleToggleItemSelect(ext.id, e.shiftKey)}
                    className="h-4 w-4 accent-indigo-500 disabled:opacity-50"
                  />
                </label>
                <div className="flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-lg border border-[#27272a] bg-[#111114]">
                  <ExtensionIcon src={ext.iconUrl} />
                </div>
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <h3 className="truncate text-[13px] font-semibold text-[#fafafa]">
                      {ext.name}
                    </h3>
                    {isCs3 && (
                      <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
                        CS3
                      </span>
                    )}
                    {isNuvio && (
                      <span className="rounded bg-cyan-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-cyan-300">
                        Nuvio
                      </span>
                    )}
                    <span className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[#a1a1aa]">
                      {ext.lang}
                    </span>
                    <span className="text-[11px] text-[#71717a] tabular-nums">
                      v{ext.version}
                    </span>
                    {isNuvio &&
                      (ext.supportedTypes ?? []).slice(0, 2).map((t) => (
                        <span
                          key={t}
                          className="rounded border border-[#27272a] bg-[#111114] px-1.5 py-0.5 text-[10px] uppercase text-[#71717a]"
                        >
                          {t}
                        </span>
                      ))}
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
                  <p className="mt-0.5 truncate text-[11px] text-[#71717a]">
                    {isNuvio
                      ? ext.description || ext.baseUrl || "Nuvio stream resolver"
                      : ext.baseUrl}
                  </p>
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
