import { describe, expect, it } from "vitest";
import { formatProgressPct, formatSeconds, getTitleInitials } from "../format";

describe("format helpers", () => {
  it("formats seconds into MM:SS and H:MM:SS cleanly", () => {
    expect(formatSeconds(0)).toBe("0:00");
    expect(formatSeconds(-5)).toBe("0:00");
    expect(formatSeconds(Number.NaN)).toBe("0:00");
    expect(formatSeconds(65)).toBe("1:05");
    expect(formatSeconds(3723)).toBe("1:02:03");
  });

  it("clamps progress percentage within 0..100", () => {
    expect(formatProgressPct(0, 100)).toBe(0);
    expect(formatProgressPct(45, 100)).toBe(45);
    expect(formatProgressPct(200, 100)).toBe(100);
    expect(formatProgressPct(50, 0)).toBe(0);
  });

  it("derives uppercase initials from titles", () => {
    expect(getTitleInitials("")).toBe("WS");
    expect(getTitleInitials("Interstellar")).toBe("IN");
    expect(getTitleInitials("Cowboy Bebop")).toBe("CB");
  });
});
