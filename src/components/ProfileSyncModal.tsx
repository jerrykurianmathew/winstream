import { Check, Loader2, LogOut, Pencil, Plus, RefreshCw, Trash2, User, X } from "lucide-react";
import { useState } from "react";
import { parseIpcError } from "../lib/tauri";
import { useSyncStore } from "../store/useSyncStore";

const AVATAR_COLORS = [
  "#6366f1",
  "#ec4899",
  "#10b981",
  "#f59e0b",
  "#06b6d4",
  "#8b5cf6",
  "#ef4444",
] as const;

function formatLastSynced(timestampMs: number | undefined): string {
  if (!timestampMs || timestampMs <= 0) return "Never synced";
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) return "Never synced";
  const diffSec = Math.floor((Date.now() - timestampMs) / 1000);
  if (diffSec < 10) return "Just now";
  if (diffSec < 60) return `${diffSec}s ago`;
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  return date.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

export function ProfileSyncModal() {
  const {
    syncModalOpen,
    setSyncModalOpen,
    syncSession,
    syncProfiles,
    activeSyncProfile,
    syncStatus,
    syncError,
    authenticateSync,
    logoutSync,
    createSyncProfile,
    renameSyncProfile,
    deleteSyncProfile,
    switchSyncProfile,
    syncActiveProfile,
  } = useSyncStore();

  const [authMode, setAuthMode] = useState<"login" | "register">("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [authBusy, setAuthBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const [showNewProfile, setShowNewProfile] = useState(false);
  const [newProfileName, setNewProfileName] = useState("");
  const [newProfileColor, setNewProfileColor] = useState<string>(AVATAR_COLORS[0]);
  const [profileBusy, setProfileBusy] = useState(false);
  const [editingProfileId, setEditingProfileId] = useState<string | null>(null);
  const [editProfileName, setEditProfileName] = useState("");
  const [editProfileColor, setEditProfileColor] = useState<string>(AVATAR_COLORS[0]);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  if (!syncModalOpen) {
    return null;
  }

  const handleClose = () => {
    setErrorMsg(null);
    setSyncModalOpen(false);
  };

  const handleAuthSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleanEmail = email.trim();
    if (!cleanEmail || !password) {
      setErrorMsg("Please enter both email and password.");
      return;
    }
    setAuthBusy(true);
    setErrorMsg(null);
    try {
      await authenticateSync(authMode, cleanEmail, password);
      setPassword("");
    } catch (err) {
      setErrorMsg(parseIpcError(err).message);
    } finally {
      setAuthBusy(false);
    }
  };

  const handleCreateProfile = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleanName = newProfileName.trim();
    if (!cleanName) {
      setErrorMsg("Profile name is required.");
      return;
    }
    setProfileBusy(true);
    setErrorMsg(null);
    try {
      await createSyncProfile(cleanName, newProfileColor);
      setNewProfileName("");
      setShowNewProfile(false);
    } catch (err) {
      setErrorMsg(parseIpcError(err).message);
    } finally {
      setProfileBusy(false);
    }
  };

  const handleLogout = async () => {
    setErrorMsg(null);
    try {
      await logoutSync();
    } catch (err) {
      setErrorMsg(parseIpcError(err).message);
    }
  };

  const statusMeta =
    syncStatus === "syncing"
      ? { label: "Syncing...", dot: "bg-indigo-400 animate-pulse", text: "text-indigo-300" }
      : syncStatus === "synced"
        ? { label: "Synced", dot: "bg-emerald-500", text: "text-emerald-300" }
        : syncStatus === "expired"
          ? { label: "Session expired — sign in again", dot: "bg-rose-500", text: "text-rose-300" }
          : syncStatus === "offline"
            ? { label: "Offline", dot: "bg-amber-400", text: "text-amber-300" }
            : { label: "Idle", dot: "bg-[#52525b]", text: "text-[#a1a1aa]" };

  const visibleProfiles = syncProfiles.filter((p) => p.deleted_at === null);

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="profile-sync-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onClick={handleClose}
    >
      <div
        className="w-full max-w-md rounded-xl border border-[#27272a] bg-[#111114] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#27272a] px-5 py-4">
          <div className="min-w-0">
            <h2 id="profile-sync-title" className="text-[15px] font-semibold text-[#fafafa]">
              {syncSession ? "Profiles & Sync" : "WinStream Sync"}
            </h2>
            <p className="mt-0.5 truncate text-[12px] text-[#a1a1aa]">
              {syncSession
                ? syncSession.email
                : "Sync profiles and playlists offline-first across devices"}
            </p>
          </div>
          <button
            type="button"
            onClick={handleClose}
            aria-label="Close profile modal"
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-[#fafafa]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5">
          {!syncSession ? (
            <>
              <div className="grid grid-cols-2 gap-1 rounded-lg border border-[#27272a] bg-[#09090b] p-1">
                <button
                  type="button"
                  onClick={() => {
                    setAuthMode("login");
                    setErrorMsg(null);
                  }}
                  className={`h-8 rounded-md text-[12px] font-medium transition-colors ${
                    authMode === "login"
                      ? "bg-[#6366f1] text-white"
                      : "text-[#a1a1aa] hover:text-[#fafafa]"
                  }`}
                >
                  Sign In
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setAuthMode("register");
                    setErrorMsg(null);
                  }}
                  className={`h-8 rounded-md text-[12px] font-medium transition-colors ${
                    authMode === "register"
                      ? "bg-[#6366f1] text-white"
                      : "text-[#a1a1aa] hover:text-[#fafafa]"
                  }`}
                >
                  Create Account
                </button>
              </div>

              <form onSubmit={(e) => void handleAuthSubmit(e)} className="space-y-3">
                <div>
                  <label
                    htmlFor="sync-email"
                    className="mb-1 block text-[12px] font-medium text-[#a1a1aa]"
                  >
                    Email
                  </label>
                  <input
                    id="sync-email"
                    type="email"
                    autoComplete="email"
                    required
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    placeholder="you@example.com"
                    className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[13px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
                  />
                </div>
                <div>
                  <label
                    htmlFor="sync-password"
                    className="mb-1 block text-[12px] font-medium text-[#a1a1aa]"
                  >
                    Password
                  </label>
                  <input
                    id="sync-password"
                    type="password"
                    autoComplete={authMode === "register" ? "new-password" : "current-password"}
                    required
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    placeholder="Enter password"
                    className="h-9 w-full rounded-lg border border-[#27272a] bg-[#09090b] px-3 text-[13px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
                  />
                </div>

                {errorMsg && (
                  <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-[12px] text-rose-300">
                    {errorMsg}
                  </div>
                )}

                <button
                  type="submit"
                  disabled={authBusy}
                  className="inline-flex h-9 w-full items-center justify-center gap-2 rounded-lg bg-[#6366f1] text-[13px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
                >
                  {authBusy && <Loader2 className="h-4 w-4 animate-spin" />}
                  <span>{authMode === "register" ? "Create Account" : "Sign In"}</span>
                </button>
              </form>
            </>
          ) : (
            <>
              <div className="flex items-center justify-between rounded-lg border border-[#27272a] bg-[#09090b] px-3 py-2">
                <div className="flex items-center gap-2 text-[12px]">
                  <span className={`h-2 w-2 rounded-full ${statusMeta.dot}`} />
                  <span className={`font-medium ${statusMeta.text}`}>{statusMeta.label}</span>
                </div>
                <span className="text-[11px] text-[#71717a] tabular-nums">
                  {formatLastSynced(syncSession.last_synced_at)}
                </span>
              </div>

              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <span className="text-[12px] font-medium text-[#a1a1aa]">Profiles</span>
                  <button
                    type="button"
                    onClick={() => {
                      setShowNewProfile((v) => !v);
                      setErrorMsg(null);
                    }}
                    className="inline-flex items-center gap-1 text-[12px] font-medium text-indigo-400 hover:text-indigo-300"
                  >
                    <Plus className="h-3.5 w-3.5" />
                    <span>New Profile</span>
                  </button>
                </div>

                {visibleProfiles.length === 0 ? (
                  <div className="flex flex-col items-center gap-1.5 rounded-lg border border-dashed border-[#27272a] bg-[#09090b] px-4 py-5 text-center">
                    <User className="h-5 w-5 text-[#52525b]" />
                    <p className="text-[12px] text-[#a1a1aa]">
                      No profiles yet. Create one to start syncing playlists.
                    </p>
                  </div>
                ) : (
                  <div className="max-h-56 space-y-1.5 overflow-y-auto pr-0.5">
                    {visibleProfiles.map((profile) => {
                      const isActive = profile.id === activeSyncProfile?.id;
                      const isEditing = editingProfileId === profile.id;
                      const isConfirmingDelete = confirmDeleteId === profile.id;
                      const initial = profile.name.trim().charAt(0).toUpperCase() || "?";

                      if (isEditing) {
                        return (
                          <form
                            key={profile.id}
                            onSubmit={(e) => {
                              e.preventDefault();
                              setProfileBusy(true);
                              setErrorMsg(null);
                              void renameSyncProfile(profile.id, editProfileName, editProfileColor)
                                .then(() => setEditingProfileId(null))
                                .catch((err) => setErrorMsg(parseIpcError(err).message))
                                .finally(() => setProfileBusy(false));
                            }}
                            className="space-y-2 rounded-lg border border-indigo-500/45 bg-[#09090b] p-2.5"
                          >
                            <input
                              type="text"
                              value={editProfileName}
                              onChange={(e) => setEditProfileName(e.target.value)}
                              maxLength={32}
                              className="h-8 w-full rounded-md border border-[#27272a] bg-[#111114] px-2.5 text-[12px] text-[#fafafa] focus:border-indigo-500 focus:outline-none"
                            />
                            <div className="flex items-center justify-between gap-2">
                              <div className="flex items-center gap-1.5">
                                {AVATAR_COLORS.map((color) => (
                                  <button
                                    key={color}
                                    type="button"
                                    aria-label={`Select color ${color}`}
                                    onClick={() => setEditProfileColor(color)}
                                    className={`h-4 w-4 rounded-full ${
                                      editProfileColor === color
                                        ? "scale-110 ring-2 ring-white/80 ring-offset-1 ring-offset-[#09090b]"
                                        : "opacity-75 hover:opacity-100"
                                    }`}
                                    style={{ backgroundColor: color }}
                                  />
                                ))}
                              </div>
                              <div className="flex items-center gap-1.5">
                                <button
                                  type="button"
                                  onClick={() => setEditingProfileId(null)}
                                  className="h-7 rounded px-2 text-[11px] text-[#a1a1aa] hover:text-[#fafafa]"
                                >
                                  Cancel
                                </button>
                                <button
                                  type="submit"
                                  disabled={profileBusy}
                                  className="h-7 rounded bg-[#6366f1] px-2.5 text-[11px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
                                >
                                  Save
                                </button>
                              </div>
                            </div>
                          </form>
                        );
                      }

                      return (
                        <div
                          key={profile.id}
                          className={`flex items-center gap-2 rounded-lg border px-2.5 py-1.5 transition-colors ${
                            isActive
                              ? "border-indigo-500/45 bg-indigo-500/12 text-[#fafafa]"
                              : "border-[#27272a] bg-[#18181b] text-[#a1a1aa] hover:border-[#3f3f46] hover:text-[#fafafa]"
                          }`}
                        >
                          <button
                            type="button"
                            onClick={() => void switchSyncProfile(profile.id)}
                            className="flex min-w-0 flex-1 items-center gap-3 text-left"
                          >
                            <span
                              className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full text-[12px] font-semibold text-white"
                              style={{ backgroundColor: profile.avatar_color }}
                            >
                              {initial}
                            </span>
                            <span className="min-w-0 flex-1 truncate text-[13px] font-medium">
                              {profile.name}
                            </span>
                            {isActive && <Check className="h-4 w-4 shrink-0 text-indigo-400" />}
                          </button>

                          {isConfirmingDelete ? (
                            <div className="flex shrink-0 items-center gap-1">
                              <button
                                type="button"
                                disabled={profileBusy}
                                onClick={() => {
                                  setProfileBusy(true);
                                  setErrorMsg(null);
                                  void deleteSyncProfile(profile.id)
                                    .then(() => setConfirmDeleteId(null))
                                    .catch((err) => setErrorMsg(parseIpcError(err).message))
                                    .finally(() => setProfileBusy(false));
                                }}
                                className="rounded bg-rose-600 px-2 py-1 text-[10px] font-semibold text-white hover:bg-rose-500 disabled:opacity-60"
                              >
                                Delete
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteId(null)}
                                className="rounded px-1.5 py-1 text-[10px] text-[#a1a1aa] hover:text-[#fafafa]"
                              >
                                No
                              </button>
                            </div>
                          ) : (
                            <div className="flex shrink-0 items-center gap-0.5">
                              <button
                                type="button"
                                aria-label={`Rename profile ${profile.name}`}
                                onClick={() => {
                                  setConfirmDeleteId(null);
                                  setEditingProfileId(profile.id);
                                  setEditProfileName(profile.name);
                                  setEditProfileColor(profile.avatar_color);
                                }}
                                className="flex h-7 w-7 items-center justify-center rounded text-[#71717a] hover:bg-[#27272a] hover:text-[#fafafa]"
                              >
                                <Pencil className="h-3.5 w-3.5" />
                              </button>
                              {visibleProfiles.length > 1 && (
                                <button
                                  type="button"
                                  aria-label={`Delete profile ${profile.name}`}
                                  onClick={() => {
                                    setEditingProfileId(null);
                                    setConfirmDeleteId(profile.id);
                                  }}
                                  className="flex h-7 w-7 items-center justify-center rounded text-[#71717a] hover:bg-rose-500/15 hover:text-rose-400"
                                >
                                  <Trash2 className="h-3.5 w-3.5" />
                                </button>
                              )}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}

                {(showNewProfile || visibleProfiles.length === 0) && (
                  <form
                    onSubmit={(e) => void handleCreateProfile(e)}
                    className="space-y-3 rounded-lg border border-[#27272a] bg-[#09090b] p-3"
                  >
                    <input
                      type="text"
                      value={newProfileName}
                      onChange={(e) => setNewProfileName(e.target.value)}
                      placeholder="Profile name"
                      maxLength={32}
                      className="h-8 w-full rounded-md border border-[#27272a] bg-[#111114] px-2.5 text-[12px] text-[#fafafa] placeholder:text-[#52525b] focus:border-indigo-500 focus:outline-none"
                    />
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-1.5">
                        {AVATAR_COLORS.map((color) => {
                          const selected = newProfileColor === color;
                          return (
                            <button
                              key={color}
                              type="button"
                              aria-label={`Select color ${color}`}
                              onClick={() => setNewProfileColor(color)}
                              className={`h-5 w-5 rounded-full transition-transform ${
                                selected ? "scale-110 ring-2 ring-white/80 ring-offset-1 ring-offset-[#09090b]" : "opacity-80 hover:opacity-100"
                              }`}
                              style={{ backgroundColor: color }}
                            />
                          );
                        })}
                      </div>
                      <button
                        type="submit"
                        disabled={profileBusy}
                        className="inline-flex h-8 items-center gap-1.5 rounded-md bg-[#6366f1] px-3 text-[12px] font-semibold text-white hover:bg-[#4f46e5] disabled:opacity-60"
                      >
                        {profileBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                        <span>Create</span>
                      </button>
                    </div>
                  </form>
                )}
              </div>

              {errorMsg && (
                <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-[12px] text-rose-300">
                  {errorMsg}
                </div>
              )}

              {syncError && (
                <div className="rounded-lg border border-red-500/35 bg-red-500/10 p-2.5 text-[12px] text-red-300 break-words [overflow-wrap:anywhere]">
                  {syncError}
                </div>
              )}

              <div className="flex items-center justify-between gap-2 border-t border-[#27272a] pt-3">
                <button
                  type="button"
                  disabled={syncStatus === "syncing" || !activeSyncProfile}
                  onClick={() => void syncActiveProfile()}
                  className="inline-flex h-9 items-center gap-1.5 rounded-lg border border-[#27272a] bg-[#18181b] px-3.5 text-[12px] font-medium text-[#fafafa] hover:bg-[#1f1f23] disabled:opacity-50"
                >
                  <RefreshCw
                    className={`h-3.5 w-3.5 ${
                      syncStatus === "syncing" ? "animate-spin text-indigo-400" : ""
                    }`}
                  />
                  <span>Sync Now</span>
                </button>
                <button
                  type="button"
                  onClick={() => void handleLogout()}
                  className="inline-flex h-9 items-center gap-1.5 rounded-lg px-3 text-[12px] font-medium text-rose-400 hover:bg-rose-500/10"
                >
                  <LogOut className="h-3.5 w-3.5" />
                  <span>Sign Out</span>
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
