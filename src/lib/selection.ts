export function toggleSelection(selected: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(selected);
  if (next.has(id)) {
    next.delete(id);
  } else {
    next.add(id);
  }
  return next;
}

export function toggleRangeSelection(
  selected: ReadonlySet<string>,
  orderedIds: readonly string[],
  anchorId: string | null,
  targetId: string
): Set<string> {
  if (!anchorId) {
    return toggleSelection(selected, targetId);
  }
  const anchorIdx = orderedIds.indexOf(anchorId);
  const targetIdx = orderedIds.indexOf(targetId);
  if (anchorIdx === -1 || targetIdx === -1) {
    return toggleSelection(selected, targetId);
  }
  const start = Math.min(anchorIdx, targetIdx);
  const end = Math.max(anchorIdx, targetIdx);
  const shouldSelect = !selected.has(targetId);
  const next = new Set(selected);
  for (let i = start; i <= end; i += 1) {
    const id = orderedIds[i];
    if (id === undefined) continue;
    if (shouldSelect) {
      next.add(id);
    } else {
      next.delete(id);
    }
  }
  return next;
}

export function areAllVisibleSelected(
  selected: ReadonlySet<string>,
  visibleIds: readonly string[]
): boolean {
  return visibleIds.length > 0 && visibleIds.every((id) => selected.has(id));
}

export function areSomeVisibleSelected(
  selected: ReadonlySet<string>,
  visibleIds: readonly string[]
): boolean {
  if (visibleIds.length === 0) return false;
  let anySelected = false;
  let allSelected = true;
  for (const id of visibleIds) {
    if (selected.has(id)) {
      anySelected = true;
    } else {
      allSelected = false;
    }
  }
  return anySelected && !allSelected;
}

export function toggleSelectAllVisible(
  selected: ReadonlySet<string>,
  visibleIds: readonly string[]
): Set<string> {
  const next = new Set(selected);
  if (areAllVisibleSelected(selected, visibleIds)) {
    for (const id of visibleIds) {
      next.delete(id);
    }
  } else {
    for (const id of visibleIds) {
      next.add(id);
    }
  }
  return next;
}

export function pruneSelection(
  selected: ReadonlySet<string>,
  validIds: Iterable<string>
): Set<string> {
  if (selected.size === 0) return new Set();
  const validSet = validIds instanceof Set ? validIds : new Set(validIds);
  const next = new Set<string>();
  for (const id of selected) {
    if (validSet.has(id)) {
      next.add(id);
    }
  }
  return next;
}
