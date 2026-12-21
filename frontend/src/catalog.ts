export type Entry = {
  alias: string;
  host: string;
  port: number | null;
  user: string | null;
  identity: string | null;
  jump: string | null;
  fallback: string | null;
  source: string;
  line: number;
  archived: boolean;
  tags?: string[];
};
export const blank: Entry = {
  alias: "",
  host: "",
  port: null,
  user: null,
  identity: null,
  jump: null,
  fallback: null,
  source: "manual",
  line: 0,
  archived: false,
};
export function signature(e: Entry) {
  return JSON.stringify([
    e.host.toLowerCase(),
    e.port,
    e.user,
    e.jump,
    e.identity,
    e.fallback,
  ]);
}
export function audit(rows: Entry[]) {
  const groups = new Map<string, Entry[]>();
  for (const e of rows.filter((r) => !r.archived)) {
    const key = e.alias.toLowerCase();
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key)!.push(e);
  }
  return rows.map((e) => {
    const group = groups.get(e.alias.toLowerCase()) || [];
    if (e.archived || group.length < 2) return "";
    return new Set(group.map(signature)).size === 1 ? "完全重複" : "同名衝突";
  });
}

// Preserve each explicit declaration, even when OpenSSH would combine blocks.
// Never evaluate local commands or transmit the original document.
export function indexConfig(raw: string, source: string) {
  const rows: Entry[] = [];
  const warnings: string[] = [];
  let aliases: string[] = [];
  let line = 0;
  let fields: Partial<Entry> = {};
  const defaults: Partial<Entry> = {};
  const inherited: Partial<Entry>[] = [];
  let global = true;
  const flush = () => {
    for (const alias of aliases) {
      const effective = { ...fields, ...defaults };
      inherited.push(effective);
      rows.push({ ...blank, host: alias, ...effective, alias, line, source });
    }
  };
  for (const [i, text] of raw.split(/\r?\n/).entries()) {
    const s = text.split("#")[0].trim();
    if (!s) continue;
    const m = s.match(/^([^\s=]+)(?:\s*=\s*|\s+)(.*)$/);
    if (!m) {
      warnings.push("L" + (i + 1) + " 語法未解析");
      continue;
    }
    const key = m[1].toLowerCase(),
      v = m[2].trim();
    if (key === "host" || key === "match") {
      flush();
      line = i + 1;
      global = key === "host" && v === "*";
      aliases = key === "host" && !global ? v.split(/\s+/) : [];
      if (
        key === "match" ||
        aliases.some((a) => !/^([a-z0-9_.][a-z0-9_.-]*)$/i.test(a))
      ) {
        warnings.push("L" + line + " 條件區塊未展開");
        aliases = [];
      }
      fields = {};
      continue;
    }
    const k = (
      {
        hostname: "host",
        port: "port",
        user: "user",
        identityfile: "identity",
        proxyjump: "jump",
      } as Record<string, string>
    )[key];
    if (!k || !v || /\s|["']/.test(v) || (k === "port" && !/^\d+$/.test(v))) {
      warnings.push("L" + (i + 1) + " 選項未匯入");
      continue;
    }
    const dest = global ? defaults : fields;
    if (k in dest || (!global && k in defaults)) {
      warnings.push("L" + (i + 1) + " 欄位重複，保留前值");
      continue;
    }
    Object.assign(dest, { [k]: k === "port" ? Number(v) : v });
  }
  flush();
  // A later Host * can supply missing values but cannot override earlier fields.
  return {
    rows: rows.map((r, i) => ({ ...r, ...defaults, ...inherited[i] })),
    warnings,
  };
}
