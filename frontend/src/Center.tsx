import Merge from "./Merge";
import HostSearch, { matchesHost, restoreHostSearchFocus, type HostAction, type SearchHost } from "./HostSearch";
import { ArchiveHostsDialog } from "./HostActions";
import Devices from "./Devices";
import { useEffect, useMemo, useState } from "react";
import {
  Alert,
  Button,
  Card,
  Input,
  Modal,
  Select,
  Space,
  Table,
  Tag,
  Typography,
  message,
} from "antd";
import axios from "axios";
import { blank, audit, indexConfig, signature, type Entry } from "./catalog";
type State = {
  review_only: boolean;
  seeded?: boolean;
  config: string;
  head: number;
  live: number;
  entries: Entry[];
  history: { revision: number; published: boolean; created: string }[];
  clients: { client: string; revision: number; updated: string }[];
  inventory: { entry: Entry; success: string | null; failure: string | null }[];
};
const api = "/api/center";
const endpoint = (e: Entry) =>
  [
    e.host,
    e.port && "port " + e.port,
    e.user,
    e.jump && "via " + e.jump,
    e.identity,
    e.fallback && "備援 " + e.fallback,
  ]
    .filter(Boolean)
    .join(" · ");
const failure = (e: any) =>
  message.error(e.response?.data?.error || "資料無法更新，請確認登入及版本");
export default function Center({ demo }: { demo: boolean }) {
  const [state, setState] = useState<State>();
  const [rows, setRows] = useState<Entry[]>([]);
  const [dirty, setDirty] = useState(false);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("active");
  const [beforeMerge, undo] = useState<Entry[]>();
  const [generation, setGeneration] = useState(0);
  const [hostAction, setHostAction] = useState<HostAction>();
  const [editor, edit] = useState<{ i: number; e: Entry }>();
  const [source, label] = useState("laptop");
  const [raw, paste] = useState("");
  const [importing, toggle] = useState(false);
  const [preview, show] = useState<{ config: string; diff: string }>();
  const [busy, setBusy] = useState(false);
  const [limit, more] = useState(10);
  const [help, guide] = useState(false);
  const parsed = useMemo(() => indexConfig(raw, source), [raw, source]);
  const issues = useMemo(() => audit(rows), [rows]);
  const count = issues.filter(Boolean).length;
  const load = async () => {
    const data: State = window.netward
      ? await window.netward.read()
      : (await axios.get<State>(api)).data;
    setState(data);
    setRows(data.entries);
    setGeneration((value) => value + 1);
    undo(undefined);
    setDirty(!!data.seeded);
  };
  useEffect(() => {
    load().catch(failure);
  }, []);
  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = true;
    };
    const guard = (event: Event) => {
      if (!window.confirm("尚有未儲存的主機修改，確定要離開嗎？"))
        event.preventDefault();
    };
    window.addEventListener("netward-leave", guard);
    window.addEventListener("beforeunload", warn);
    return () => {
      window.removeEventListener("beforeunload", warn);
      window.removeEventListener("netward-leave", guard);
    };
  }, [dirty]);
  function change(next: Entry[]) {
    setRows(next);
    undo(undefined);
    setDirty(true);
    show(undefined);
  }
  function add(entries: Entry[]) {
    const key = (e: Entry) =>
      JSON.stringify([e.source, e.line, e.alias, signature(e)]);
    const seen = new Set(rows.map(key));
    const fresh = entries.filter((e) => !seen.has(key(e)));
    change([...rows, ...fresh]);
    message.info(
      "已加入 " +
        fresh.length +
        " 筆，略過 " +
        (entries.length - fresh.length) +
        " 筆既有資料",
    );
    setFilter("active");
    setQuery("");
  }
  async function submit(action: string) {
    setBusy(true);
    try {
      if (window.netward) {
        await window.netward.save(state!.head, rows);
        await load();
        message.success("已加密儲存至本機");
        return;
      }
      const { data } = await axios.post(api, {
        entries: rows,
        base: state?.head,
        action,
      });
      if (action === "preview") show(data);
      else {
        show(undefined);
        await load();
        message.success(
          action === "draft" ? "已存草稿" : "已發布，客戶端可拉取新版本",
        );
      }
    } catch (e) {
      failure(e);
    } finally {
      setBusy(false);
    }
  }
  const list = rows.map((e, i) => {
    const hits =
      state?.inventory.filter(
        (r) =>
          r.entry.alias === e.alias &&
          r.entry.source === e.source &&
          signature(r.entry) === signature(e),
      ) || [];
    const last = hits.length === 1 ? hits[0] : undefined;
    const stale =
      last?.success &&
      Date.parse(last.success.replace(" ", "T") + "Z") <
        Date.now() - 90 * 86400000;
    const failed =
      last?.failure && (!last.success || last.failure > last.success);
    return {
      e,
      i,
      issue: issues[i],
      last,
      health: failed
        ? "近期失敗"
        : stale
          ? "逾 90 天"
          : last?.success
            ? "有成功紀錄"
            : "未驗證",
    };
  });
  const hosts: SearchHost[] = list.map(({ e, i, issue, health }) => ({
    id: `${generation}:${i}`,
    aliases: [e.alias],
    host: e.host,
    port: e.port,
    users: e.user ? [e.user] : [],
    tags: [...(e.tags || []), health, ...(issue ? [issue] : [])],
    source: e.source + (e.line ? " L" + e.line : ""),
    archived: e.archived,
  }));
  const indicesFor = (ids: string[]) => new Set(hosts.flatMap((host, i) => ids.includes(host.id) ? [i] : []));
  function applyArchive() {
    if (!hostAction || busy) return;
    const indices = indicesFor(hostAction.ids);
    if (!indices.size || indices.size !== hostAction.ids.length) return;
    change(rows.map((entry, i) => indices.has(i) ? { ...entry, archived: hostAction.kind === "archive" } : entry));
    setHostAction(undefined);
  }
  const visible = list.filter(
    ({ e, i, issue, health }) =>
      (filter === "archive" ? e.archived : !e.archived) &&
      (filter !== "issues" || issue) &&
      (filter !== "review" || ["近期失敗", "逾 90 天"].includes(health)) &&
      (matchesHost(hosts[i], query) || endpoint(e).toLowerCase().includes(query.toLowerCase())),
  );
  const localSearch = window.netward && <div className="desktop-host-search">
    <HostSearch rows={hosts} scope="本機 SSH 草稿" ready={!!state && !busy} actionOpen={!!editor || !!hostAction}
      onAction={(action) => {
        if (busy || !state) return;
        if (action.kind !== "edit") setHostAction(action);
        else {
          const [i] = indicesFor(action.ids);
          if (i !== undefined) edit({ i, e: rows[i] });
        }
      }} />
  </div>;
  if (!state)
    return <>{localSearch}<Button onClick={() => load().catch(failure)}>載入 SSH 中心</Button></>;
  return <>
    {localSearch}
    <Space orientation="vertical" size={18} style={{ width: "100%" }}>
      <div>
        <Typography.Title level={2}>SSH 中心</Typography.Title>
        {state.review_only && (
          <Alert
            showIcon
            type="info"
            style={{ marginBottom: 12 }}
            title={
              window.netward
                ? "本機草稿 · 不會自動上傳"
                : "Mac SSH 設定 · 隔離草稿"
            }
            description={
              window.netward
                ? "可匯入、搜尋、編輯與自動整理。按儲存草稿將版本加密存於本機，裝置同步的檔案與草稿分開。"
                : "可搜尋、編輯、封存和儲存草稿。保留明確的 Host 區塊及來源行號，未載入轉送、金鑰驗證及其他進階規則。已停用發布與同步，不會變更原始檔案。"
            }
          />
        )}
        {demo && (
          <Alert
            showIcon
            type="info"
            style={{ marginBottom: 12 }}
            title="本機體驗 · 兩個隔離的同步目錄"
            description="試著編輯 studio 的連接埠，按「比較並發布」並確認。約 15 秒後查看下方兩端版本。只使用合成設定，沒有連到實機。"
          />
        )}
        <Space wrap>
          <Tag color="blue">
            {state.live ? "已發布 v" + state.live : "尚未發布"}
          </Tag>
          <Tag>
            {dirty
              ? "本次修改未儲存"
              : !state.head
                ? "尚無版本"
                : state.head > state.live
                  ? "草稿 v" + state.head
                  : "與發布版一致"}
          </Tag>
          {state.live > 0 && (
            <Button
              onClick={() => {
                const a = document.createElement("a");
                a.href = URL.createObjectURL(
                  new Blob([state.config], { type: "text/plain" }),
                );
                a.download = "netward-v" + state.live + ".conf";
                a.click();
                setTimeout(() => URL.revokeObjectURL(a.href), 1000);
              }}
            >
              下載發布版
            </Button>
          )}
          {!state.review_only && (
            <Button onClick={() => guide(true)}>手動同步說明</Button>
          )}
          <Button
            disabled={dirty || busy}
            onClick={() => load().catch(failure)}
          >
            更新狀態
          </Button>
        </Space>
      </div>
      <Card
        title="主機設定"
        extra={
          <Space wrap>
            <Button onClick={() => toggle(true)}>匯入設定</Button>
            <Button onClick={() => edit({ i: rows.length, e: { ...blank } })}>
              新增主機
            </Button>
          </Space>
        }
      >
        {!rows.length && (
          <Alert
            showIcon
            type="info"
            title="先匯入一份 SSH config，或從資產清單加入主機。修改完成後先儲存草稿，再比較並發布。"
          />
        )}
        <Space wrap style={{ marginBlock: 16 }}>
          <Input.Search
            allowClear
            placeholder="找別名、IP、帳號、來源或跳板"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            style={{ width: 300 }}
          />
          <Select
            style={{ width: 170 }}
            value={filter}
            onChange={setFilter}
            options={[
              ["active", "使用中"],
              ["issues", "重複與衝突 · " + count],
              [
                "review",
                "待檢查 · " +
                  list.filter(
                    (r) =>
                      !r.e.archived &&
                      ["近期失敗", "逾 90 天"].includes(r.health),
                  ).length,
              ],
              ["archive", "已封存"],
            ].map(([value, label]) => ({ value, label }))}
          />
          <Merge
            rows={rows}
            disabled={busy}
            selection={hostAction?.kind === "merge" ? indicesFor(hostAction.ids) : undefined}
            onSelectionClose={() => setHostAction(undefined)}
            apply={(next) => {
              change(next);
              undo(rows);
              if (hostAction?.kind !== "merge") {
                setFilter("active");
                setQuery("");
              }
            }}
          />
          {beforeMerge && (
            <Button
              onClick={() => {
                change(beforeMerge);
                undo(undefined);
              }}
            >
              還原合併前工作區
            </Button>
          )}
          <Button
            loading={busy}
            aria-label="儲存草稿"
            disabled={!dirty || busy}
            onClick={() => submit("draft")}
          >
            儲存草稿
          </Button>
          <Button
            loading={busy}
            type="primary"
            aria-label="比較並發布"
            disabled={
              state.review_only ||
              busy ||
              !!count ||
              (!rows.length && !state.live)
            }
            onClick={() => submit("preview")}
          >
            比較並發布
          </Button>
        </Space>
        {count > 0 && (
          <Alert
            type="warning"
            showIcon
            title={"有 " + count + " 筆同名設定，請比較後改名或封存。"}
            action={
              <Button
                onClick={() => {
                  setFilter("issues");
                  setQuery("");
                }}
              >
                查看
              </Button>
            }
          />
        )}
        <Table
          rowKey="i"
          dataSource={visible}
          scroll={{ x: 810 }}
          pagination={{ pageSize: 12 }}
          columns={[
            {
              title: "SSH 別名",
              render: (_, r) => (
                <>
                  <Button type="link" onClick={() => edit(r)}>
                    {r.e.alias}
                  </Button>
                  {r.issue && <Tag color="orange">{r.issue}</Tag>}
                </>
              ),
            },
            { title: "連線設定", render: (_, r) => endpoint(r.e) },
            {
              title: "來源",
              render: (_, r) => r.e.source + (r.e.line ? " L" + r.e.line : ""),
            },
            {
              title: "盤點紀錄 · UTC",
              render: (_, r) => (
                <>
                  {r.health}
                  {r.last?.success && <div>成功 {r.last.success}</div>}
                  {r.last?.failure && <div>失敗 {r.last.failure}</div>}
                </>
              ),
            },
            {
              title: "操作",
              render: (_, r) => (
                <Space>
                  <Button onClick={() => edit(r)}>編輯</Button>
                  <Button
                    disabled={busy}
                    onClick={() => setHostAction({ kind: r.e.archived ? "restore" : "archive", ids: [hosts[r.i].id] })}
                  >
                    {r.e.archived ? "解封" : "封存"}
                  </Button>
                </Space>
              ),
            },
          ]}
        />
        <Typography.Text type="secondary">
          只有來源、別名和連線設定一致的資產才顯示盤點紀錄。近期失敗或超過 90
          天未成功只提醒檢查，不會自動刪除。
        </Typography.Text>
      </Card>
      {!state.review_only && <Devices live={state.live} />}
      {state.clients.length > 0 && (
        <Card title="手動同步紀錄" extra="僅表示曾寫入設定片段">
          {state.clients.map((c) => (
            <p key={c.client}>
              <Tag color={c.revision === state.live ? "green" : "orange"}>
                v{c.revision}
              </Tag>
              {c.client} · {c.updated} UTC
            </p>
          ))}
        </Card>
      )}
      <Card
        title="版本歷史"
        extra={state.review_only ? "可載入舊版" : "載入舊版後可重新發布"}
      >
        {state.history.slice(0, limit).map((h) => (
          <p key={h.revision}>
            <Button
              disabled={dirty || busy}
              onClick={async () => {
                try {
                  if (window.netward) {
                    change((await window.netward.read(h.revision)).entries);
                    setGeneration((value) => value + 1);
                    return;
                  }
                  const { data } = await axios.get(api, {
                    params: { revision: h.revision },
                  });
                  change(data.entries);
                  setGeneration((value) => value + 1);
                } catch (e) {
                  failure(e);
                }
              }}
            >
              載入 v{h.revision}
            </Button>{" "}
            {h.published ? "發布" : "草稿"} · {h.created} UTC
          </p>
        ))}
        {state.history.length > limit && (
          <Button onClick={() => more(limit + 20)}>更多歷史版本</Button>
        )}
      </Card>
      <Modal
        title="匯入至工作區"
        open={importing}
        onCancel={() => {
          toggle(false);
          paste("");
        }}
        footer={null}
      >
        <Space orientation="vertical" style={{ width: "100%" }}>
          <Button
            disabled={!state.inventory.length}
            onClick={() => {
              add(state.inventory.map((r) => r.entry));
              toggle(false);
              paste("");
            }}
          >
            加入資產清單有效項目（{state.inventory.length}）
          </Button>
          <Input
            addonBefore="來源名稱"
            value={source}
            onChange={(e) => label(e.target.value)}
          />
          <input
            type="file"
            onChange={async (e) => {
              const file = e.target.files?.[0];
              if (file && file.size <= 524288) paste(await file.text());
              else message.error("請選擇 512 KiB 以下的設定檔");
              e.target.value = "";
            }}
          />
          <Input.TextArea
            rows={6}
            value={raw}
            onChange={(e) => paste(e.target.value)}
            placeholder="也可貼上 SSH config，請勿貼入私鑰。原文留在瀏覽器。"
          />
          <p>
            依明確 Host 區塊列出候選項，保留來源行號。Include、Match
            和其他動態規則不會執行。請核對後再發布。
          </p>
          {parsed.warnings.length > 0 && (
            <Alert
              type="warning"
              title={"需核對 " + parsed.warnings.length + " 處"}
              description={parsed.warnings.slice(0, 10).join("、")}
            />
          )}
          <div style={{ maxHeight: 160, overflow: "auto" }}>
            {parsed.rows.map((r, i) => (
              <div key={i}>
                L{r.line} · {r.alias} → {endpoint(r)}
              </div>
            ))}
          </div>
          <Button
            type="primary"
            disabled={
              !parsed.rows.length || !/^([a-z0-9_.][a-z0-9_.-]*)$/i.test(source)
            }
            onClick={() => {
              add(parsed.rows);
              toggle(false);
              paste("");
            }}
          >
            加入 {parsed.rows.length} 筆候選設定
          </Button>
        </Space>
      </Modal>
      <ArchiveHostsDialog action={hostAction} rows={hosts.filter((host) => hostAction?.ids.includes(host.id))}
        close={() => setHostAction(undefined)} apply={applyArchive} busy={busy} />
      <Modal
        title="編輯 SSH 主機"
        afterClose={restoreHostSearchFocus}
        open={!!editor}
        onCancel={() => edit(undefined)}
        okText="保留修改"
        cancelText="取消"
        onOk={() => {
          if (!editor) return;
          const e = editor.e;
          if (
            !e.alias.trim() ||
            !e.host.trim() ||
            (e.port !== null &&
              (!Number.isInteger(e.port) || e.port < 1 || e.port > 65535))
          )
            return message.error("請填寫別名、主機與有效的埠號");
          const next = [...rows];
          next[editor.i] = editor.e;
          change(next);
          edit(undefined);
        }}
      >
        {editor &&
          (
            [
              ["alias", "別名"],
              ["host", "HostName"],
              ["port", "Port"],
              ["user", "User"],
              ["identity", "IdentityFile"],
              ["jump", "ProxyJump"],
              ["fallback", "備援 IP"],
            ] as const
          ).map(([k, title]) => (
            <label key={k}>
              {title}
              <Input
                type={k === "port" ? "number" : "text"}
                value={editor.e[k] ?? ""}
                onChange={(event) => {
                  const v = event.target.value;
                  edit({
                    ...editor,
                    e: {
                      ...editor.e,
                      [k]:
                        k === "port"
                          ? v
                            ? Number(v)
                            : null
                          : v || (["alias", "host"].includes(k) ? "" : null),
                    },
                  });
                }}
              />
            </label>
          ))}
        {window.netward && editor && <label>標籤
          <Select mode="tags" value={editor.e.tags || []} style={{ width: "100%" }}
            onChange={(tags: string[]) => edit({ ...editor, e: { ...editor.e, tags } })} />
        </label>}
        <p>
          選填備援時，主路徑與備援需為同一設備的兩個
          IP，使用相同埠，不支援跳板。請先為別名核對主機金鑰。主路徑 TCP
          不通才選備援。
        </p>
      </Modal>
      <Modal
        width={780}
        title="已發布版本與本次設定"
        open={!!preview}
        onCancel={() => show(undefined)}
        onOk={() => submit("publish")}
        confirmLoading={busy}
        okText="確認發布"
        cancelText="返回"
      >
        <p>
          所有配對裝置都會自動取得此設定。曾手動拉取的裝置包括{" "}
          {state.clients.map((c) => c.client).join("、") || "（無）"}。
        </p>
        <pre style={{ overflow: "auto", maxHeight: "50vh" }}>
          {preview?.diff || "連線設定沒有差異"}
        </pre>
        <details>
          <summary>完整設定</summary>
          <pre style={{ overflow: "auto" }}>{preview?.config}</pre>
        </details>
      </Modal>
      <Modal
        title="手動同步"
        open={help}
        onCancel={() => guide(false)}
        footer={null}
      >
        <p>
          在已安裝 Netward
          的電腦執行，替換裝置名稱及信箱。從新郵件複製尚未使用的登入連結到標準輸入。請在私人終端操作。
        </p>
        <pre style={{ whiteSpace: "pre-wrap" }}>
          netward center --server {location.origin} --email you@example.org sync
          --client laptop --directory ~/.ssh/netward
        </pre>
        <p>
          先看差異，再加 --apply 寫入。若設定含備援，核對後加
          --allow-routing。確認本機設定順序和同名項目後，在 SSH config
          前段引用專用檔案。
        </p>
        <code>Include ~/.ssh/netward/netward.conf</code>
        <p>
          用 ssh -G 別名 檢查結果。需要 OpenSSH，備援需能從 PATH 找到
          netward。離線仍可使用上次寫入的版本。
        </p>
      </Modal>
    </Space>
  </>;
}
