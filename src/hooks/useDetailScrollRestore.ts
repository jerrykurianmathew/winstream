import { useEffect, useRef, type RefObject } from "react";

export function useDetailScrollRestore(
  isDetailOpen: boolean,
  anchorRef: RefObject<HTMLElement | null>
): void {
  const wasOpenRef = useRef(false);
  const savedTopRef = useRef(0);

  useEffect(() => {
    const main = anchorRef.current?.closest("main") ?? null;
    if (isDetailOpen && !wasOpenRef.current) {
      savedTopRef.current = main?.scrollTop ?? 0;
      if (main) main.scrollTop = 0;
    } else if (!isDetailOpen && wasOpenRef.current) {
      const targetTop = savedTopRef.current;
      window.requestAnimationFrame(() => {
        const currentMain = anchorRef.current?.closest("main") ?? null;
        if (currentMain) {
          currentMain.scrollTop = targetTop;
        }
      });
    }
    wasOpenRef.current = isDetailOpen;
  }, [anchorRef, isDetailOpen]);
}
