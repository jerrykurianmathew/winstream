export interface Cs3RepoTryAddResult {
  matched: boolean;
  repo?: {
    url: string;
    name: string;
    addedAt: number;
    lastFetchedAt?: number | null;
    lastError?: string | null;
    extensionCount?: number;
  };
}

export interface Cs3RepoTestTryResult {
  matched: boolean;
  result?: {
    ok: boolean;
    url: string;
    extensionCount: number;
    latencyMs: number;
    message: string;
  };
}

interface WinStreamCloudStreamBridge {
  isAvailable: () => boolean;
  invoke: (callId: string, method: string, argsJson: string) => void;
}

declare global {
  interface Window {
    WinStreamCloudStream?: WinStreamCloudStreamBridge;
    __onCs3Result?: (callId: string, ok: boolean, payload: string) => void;
  }
}

export const CLOUDSTREAM_ID_PREFIX = "cs3:";
export const PHISHER_CS3_REPO_URL =
  "https://raw.githubusercontent.com/phisher98/cloudstream-extensions-phisher/refs/heads/builds/repo.json";

const CS3_CALL_TIMEOUT_MS = 45_000;

interface PendingCs3Call {
  resolve: (value: unknown) => void;
  reject: (reason: Error) => void;
  timer: number;
}

const pendingCalls = new Map<string, PendingCs3Call>();
let nextCallSeq = 1;
let handlerInstalled = false;

function ensureCallbackInstalled(): void {
  if (handlerInstalled || typeof window === "undefined") return;
  handlerInstalled = true;
  window.__onCs3Result = (callId: string, ok: boolean, payload: string) => {
    const pending = pendingCalls.get(callId);
    if (!pending) return;
    pendingCalls.delete(callId);
    window.clearTimeout(pending.timer);
    if (!ok) {
      pending.reject(new Error(payload || "CloudStream host error"));
      return;
    }
    try {
      pending.resolve(JSON.parse(payload));
    } catch (err) {
      pending.reject(
        err instanceof Error ? err : new Error("Invalid JSON returned by CloudStream host")
      );
    }
  };
}

export function hasNativeCloudStreamHost(): boolean {
  if (typeof window === "undefined") return false;
  try {
    return Boolean(window.WinStreamCloudStream?.isAvailable());
  } catch {
    return false;
  }
}

export function isCloudStreamExtensionId(id: string): boolean {
  return id.startsWith(CLOUDSTREAM_ID_PREFIX);
}

export function isCloudStreamExtension(ext: { id?: string; kind?: string }): boolean {
  return (
    ext.kind?.toLowerCase() === "cloudstream" ||
    Boolean(ext.id && isCloudStreamExtensionId(ext.id))
  );
}

export function looksLikeCloudStreamRepoUrl(url: string): boolean {
  const lower = url.trim().toLowerCase();
  return (
    lower.includes("cloudstream") ||
    lower.endsWith("/repo.json") ||
    lower.includes("/builds/repo.json") ||
    lower.includes("plugins.json")
  );
}

export function cs3Invoke<T>(
  method: string,
  args: Record<string, unknown> = {}
): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    if (typeof window === "undefined" || !window.WinStreamCloudStream) {
      reject(new Error("CloudStream (.cs3) runtime is only available on Android."));
      return;
    }
    ensureCallbackInstalled();
    const callId = `cs3_${nextCallSeq++}_${Date.now()}`;
    const timer = window.setTimeout(() => {
      if (pendingCalls.delete(callId)) {
        reject(new Error(`CloudStream host timed out calling ${method}`));
      }
    }, CS3_CALL_TIMEOUT_MS);

    pendingCalls.set(callId, {
      resolve: (value) => resolve(value as T),
      reject,
      timer,
    });

    try {
      window.WinStreamCloudStream.invoke(callId, method, JSON.stringify(args));
    } catch (err) {
      pendingCalls.delete(callId);
      window.clearTimeout(timer);
      reject(
        err instanceof Error ? err : new Error(`Failed to invoke CloudStream ${method}`)
      );
    }
  });
}
