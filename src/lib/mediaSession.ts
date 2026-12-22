import { useEffect } from "react";

interface MediaSessionOptions {
  active: boolean;
  title: string;
  artist?: string;
  artworkUrl?: string;
  playing: boolean;
  onPlay: () => void;
  onPause: () => void;
  onSeekBackward: () => void;
  onSeekForward: () => void;
  onNextTrack?: () => void;
  onSeekTo?: (secs: number) => void;
}

export function useMediaSession({
  active,
  title,
  artist,
  artworkUrl,
  playing,
  onPlay,
  onPause,
  onSeekBackward,
  onSeekForward,
  onNextTrack,
  onSeekTo,
}: MediaSessionOptions): void {
  useEffect(() => {
    if (!active || typeof navigator === "undefined" || !("mediaSession" in navigator)) {
      return;
    }
    const ms = navigator.mediaSession;
    try {
      ms.metadata = new MediaMetadata({
        title,
        artist: artist ?? "WinStream",
        artwork: artworkUrl ? [{ src: artworkUrl }] : undefined,
      });
    } catch {
      // Ignore if environment rejects artwork format
    }
    ms.playbackState = playing ? "playing" : "paused";

    const safeSet = (
      action: MediaSessionAction,
      handler: MediaSessionActionHandler | null
    ) => {
      try {
        ms.setActionHandler(action, handler);
      } catch {
        // Unsupported action on platform
      }
    };

    safeSet("play", () => onPlay());
    safeSet("pause", () => onPause());
    safeSet("seekbackward", () => onSeekBackward());
    safeSet("seekforward", () => onSeekForward());
    safeSet("nexttrack", onNextTrack ? () => onNextTrack() : null);
    safeSet(
      "seekto",
      onSeekTo
        ? (details) => {
            if (typeof details.seekTime === "number" && Number.isFinite(details.seekTime)) {
              onSeekTo(details.seekTime);
            }
          }
        : null
    );

    return () => {
      safeSet("play", null);
      safeSet("pause", null);
      safeSet("seekbackward", null);
      safeSet("seekforward", null);
      safeSet("nexttrack", null);
      safeSet("seekto", null);
      try {
        ms.playbackState = "none";
      } catch {
        // Ignore cleanup errors
      }
    };
  }, [active, artworkUrl, artist, onNextTrack, onPause, onPlay, onSeekBackward, onSeekForward, onSeekTo, playing, title]);
}
