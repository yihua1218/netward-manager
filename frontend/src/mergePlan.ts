import { signature, type Entry } from "./catalog.ts";

// Only opaque equality labels and record order are sent to a model.
export function plan(rows: Entry[], selection?: ReadonlySet<number>) {
  const byName = new Map<string, number[]>();
  rows.forEach((r, i) => {
    if (r.archived || (selection && !selection.has(i))) return;
    const k = r.alias.toLowerCase();
    if (!byName.has(k)) byName.set(k, []);
    byName.get(k)!.push(i);
  });
  const groups = [...byName.values()].filter((ids) => ids.length > 1);
  const labels = new Map<string, number>();
  const label = (s: string | null) => {
    if (!s) return null;
    if (!labels.has(s)) labels.set(s, labels.size + 1);
    return labels.get(s);
  };
  const candidates = groups.flatMap((ids) => {
    const seen = new Set<string>();
    const unique = ids.filter((i) => {
      const k = signature(rows[i]);
      if (seen.has(k)) return false;
      seen.add(k);
      return true;
    });
    if (unique.length < 2) return [];
    return [
      {
        group: ids[0],
        choices: unique.map((i) => {
          const e = rows[i];
          return {
            id: i,
            source: label(e.source),
            host: label(e.host),
            port: label(e.port?.toString() || null),
            account: label(e.user),
            identity: label(e.identity),
            jump: label(e.jump),
            alternate: label(e.fallback),
            copies: ids.filter((j) => signature(rows[j]) === signature(e))
              .length,
          };
        }),
      },
    ];
  });
  return { groups, candidates };
}
export function mergeRows(rows: Entry[], choices?: unknown, selection?: ReadonlySet<number>) {
  const { groups, candidates } = plan(rows, selection);
  if (
    choices !== undefined &&
    (!Array.isArray(choices) ||
      choices.length !== candidates.length ||
      !candidates.every((c, i) => c.choices.some((o) => o.id === choices[i])))
  )
    throw Error("模型回答未通過候選檢查，未變更資料");
  const selected = new Map(
    candidates.map((c, i) => [
      c.group,
      Array.isArray(choices) ? choices[i] : c.group,
    ]),
  );
  const names = new Set(rows.map((r) => r.alias.toLowerCase()));
  const next = rows.map((r) => ({ ...r }));
  let renamed = 0,
    archived = 0;
  for (const group of groups) {
    const keep = selected.get(group[0]) ?? group[0];
    const seen = new Set([signature(rows[keep])]);
    for (const i of group) {
      if (i === keep) continue;
      const e = next[i],
        k = signature(e);
      if (seen.has(k)) {
        e.archived = true;
        archived++;
        continue;
      }
      seen.add(k);
      const base = e.alias.includes(":") ? "ipv6" : e.alias.slice(0, 238);
      let j = 2;
      while (names.has((base + "-alt" + j).toLowerCase())) j++;
      e.alias = base + "-alt" + j;
      names.add(e.alias.toLowerCase());
      renamed++;
    }
  }
  return { next, renamed, archived };
}
