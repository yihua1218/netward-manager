import { useState } from "react";
import { Alert, Button, Input, Modal, Space, message } from "antd";
import type { Entry } from "./catalog";
import { mergeRows, plan } from "./mergePlan";
import { hostEndpoint, restoreHostSearchFocus } from "./HostSearch";
export default function Merge({
  rows,
  apply,
  disabled,
  selection,
  onSelectionClose,
}: {
  rows: Entry[];
  apply: (next: Entry[]) => void;
  disabled: boolean;
  selection?: ReadonlySet<number>;
  onSelectionClose?: () => void;
}) {
  const [open, toggle] = useState(false);
  const [code, input] = useState("");
  const [device, setDevice] = useState("");
  const [model, setModel] = useState("");
  const [clients, setClients] = useState<
    { id: string; paired: boolean; expires: number }[]
  >([]);
  const [loaded, ready] = useState(false);
  const desktop = window.netward;
  async function refresh() {
    try {
      if (desktop) {
        const r = await desktop.ai("status");
        setDevice(r.id || "");
      } else {
        const r = await fetch("/api/ai", { redirect: "error" });
        if (!r.ok) throw Error();
        const d = await r.json();
        setModel(d.model || "");
        setClients(d.clients);
      }
      ready(true);
    } catch {
      fail("無法讀取 AI 授權，請確認登入與服務版本。");
    }
  }
  async function authorize(id?: string) {
    working(true);
    fail("");
    try {
      if (desktop) {
        const r = await desktop.ai("pair", code.trim());
        if (!r.id) throw Error();
        input("");
      } else {
        const r = await fetch("/api/ai" + (id ? "/" + id : ""), {
          method: id ? "DELETE" : "POST",
          redirect: "error",
          headers: { "Content-Type": "application/json" },
          body: id ? undefined : "{}",
        });
        if (!r.ok) throw Error();
        input(id ? "" : (await r.json()).code);
      }
      await refresh();
    } catch {
      fail("授權操作失敗，請確認配對碼有效、系統可加密或撤銷舊授權後再試。");
    } finally {
      working(false);
    }
  }
  const [busy, working] = useState(false);
  const [error, fail] = useState("");
  const { groups, candidates } = plan(rows, selection);
  const preview = selection ? mergeRows(rows, undefined, selection) : undefined;
  const close = () => {
    input("");
    ready(false);
    setClients([]);
    setModel("");
    setDevice("");
    toggle(false);
    onSelectionClose?.();
    fail("");
  };
  async function run(ai: boolean) {
    working(true);
    fail("");
    try {
      let picks: unknown = undefined;
      if (ai && candidates.length) {
        const r = desktop
          ? await desktop.ai("merge", candidates)
          : await fetch("/api/ai/merge", {
              method: "POST",
              redirect: "error",
              signal: AbortSignal.timeout(45000),
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify(candidates),
            });
        if (r.status === 401) {
          setDevice("");
          throw Error(desktop ? "請重新配對 AI 裝置" : "請重新登入");
        }
        if (r.status === 429) throw Error("請等 10 秒再試");
        if (r.status === 400) throw Error("請縮小至 64 組、256 個候選以內");
        if (r.status !== 200)
          throw Error(
            "模型服務無法使用，請檢查後端授權和模型設定。資料未變更。",
          );
        picks = ("json" in r ? await r.json() : r).picks;
        if (!Array.isArray(picks)) throw Error("模型未回傳有效選擇");
      }
      const result = mergeRows(rows, picks, selection);
      apply(result.next);
      close();
      message.success(
        "已封存 " +
          result.archived +
          " 筆相同設定，另保留 " +
          result.renamed +
          " 個不同入口。請檢查草稿。",
      );
    } catch (e) {
      fail(
        e instanceof Error && /^(請|模型)/.test(e.message)
          ? e.message
          : "無法完成模型請求，請檢查網路與後端服務。資料未變更。",
      );
    } finally {
      working(false);
    }
  }
  return (
    <>
      <Button
        disabled={disabled}
        onClick={() => {
          toggle(true);
          void refresh();
        }}
      >
        AI 自動整理
      </Button>
      <Modal
        width={650}
        open={open || !!selection}
        afterClose={restoreHostSearchFocus}
        onCancel={close}
        closable={!busy}
        maskClosable={false}
        keyboard={!busy}
        title={selection ? "合併 SSH Host 預覽" : "自動合併重複設定"}
        footer={null}
      >
        <Space orientation="vertical" style={{ width: "100%" }}>
          <Alert
            showIcon
            type="info"
            title={
              groups.length +
              " 組重名，其中 " +
              candidates.length +
              " 組連線設定不同"
            }
            description="相同欄位只保留一筆，其他封存。有差異時挑選主要入口，其餘改名 -alt2 等，保留帳號、埠和跳板。僅處理已匯入欄位，不改原始檔。"
          />
          {selection && preview && (
            <>
              <ul className="host-action-selection">
                {[...selection].map((i) => {
                  const entry = rows[i];
                  const next = preview.next[i];
                  const result = next.archived
                    ? "封存重複設定"
                    : next.alias !== entry.alias
                      ? `保留為 ${next.alias}`
                      : "保留原設定";
                  return (
                    <li key={i}>
                      <strong>{entry.alias}</strong> ·{" "}
                      <code>{hostEndpoint(entry)}</code>
                      {entry.user && ` · ${entry.user}`} · {entry.source}
                      {entry.line ? ` L${entry.line}` : ""} → {result}
                    </li>
                  );
                })}
              </ul>
              {!groups.length && <p>選取項目沒有需要整理的同名設定。</p>}
              <Space>
                <Button onClick={close}>取消</Button>
                <Button
                  type="primary"
                  disabled={disabled || !groups.length}
                  onClick={() => run(false)}
                >
                  確認合併
                </Button>
              </Space>
            </>
          )}
          {!selection && (
            <>
              {loaded &&
                (desktop ? (
                  <Space orientation="vertical">
                    {device ? (
                      <span>
                        AI 裝置 {device.slice(0, 8)} · 授權有效性會在使用時確認
                      </span>
                    ) : (
                      <span>
                        請在網站登入後開啟「AI 自動整理」，建立 AI
                        配對碼。這項授權不會開啟 SSH 同步。
                      </span>
                    )}
                    <Button onClick={() => void desktop.online()}>
                      開啟網站登入
                    </Button>
                    {!device && (
                      <Space>
                        <Input.Password
                          autoComplete="off"
                          placeholder="一次性 AI 配對碼"
                          value={code}
                          onChange={(e) => input(e.target.value)}
                        />
                        <Button
                          disabled={busy || !code.trim()}
                          onClick={() => void authorize()}
                        >
                          配對 AI
                        </Button>
                      </Space>
                    )}
                  </Space>
                ) : (
                  <Space orientation="vertical">
                    {model ? (
                      <>
                        <span>後端模型 · {model}</span>
                        <Button
                          disabled={busy}
                          onClick={() => void authorize()}
                        >
                          建立 AI 配對碼
                        </Button>
                        {code && (
                          <>
                            <span>
                              僅供一台桌面 App 使用，10 分鐘內有效。請勿分享。
                            </span>
                            <Input.Password readOnly value={code} />
                            <Button
                              onClick={() =>
                                navigator.clipboard
                                  .writeText(code)
                                  .then(() => message.success("已複製"))
                                  .catch(() => fail("請手動複製配對碼"))
                              }
                            >
                              複製 AI 配對碼
                            </Button>
                          </>
                        )}
                      </>
                    ) : (
                      <span>此帳號尚未啟用後端 AI，可使用本機合併。</span>
                    )}
                    {clients.map((c) => (
                      <Space key={c.id}>
                        {" "}
                        {c.id.slice(0, 8)} · {c.paired ? "已配對" : "等待配對"}{" "}
                        · {new Date(c.expires * 1000).toLocaleString()} 到期{" "}
                        <Button
                          danger
                          disabled={busy}
                          onClick={() => void authorize(c.id)}
                        >
                          撤銷 AI
                        </Button>
                      </Space>
                    ))}
                    {clients.length > 0 && (
                      <Button disabled={busy} onClick={() => void refresh()}>
                        更新配對狀態
                      </Button>
                    )}
                  </Space>
                ))}
              <p>
                AI 會經 Netward
                後端送出匿名候選，可能產生費用。只傳欄位相等關係、順序及次數，不傳實際主機、帳號、IP
                或檔案內容。
              </p>
              <details>
                <summary>檢視模型將收到的候選資料</summary>
                <pre style={{ maxHeight: 200, overflow: "auto" }}>
                  {JSON.stringify(candidates, null, 2)}
                </pre>
              </details>
              {error && <Alert type="error" title={error} />}
              <Space wrap>
                <Button
                  loading={busy}
                  type="primary"
                  disabled={
                    !candidates.length || !loaded || !(desktop ? device : model)
                  }
                  onClick={() => run(true)}
                >
                  AI 選擇並合併
                </Button>
                <Button
                  disabled={busy || !groups.length}
                  onClick={() => run(false)}
                >
                  本機合併，優先第一筆
                </Button>
              </Space>
            </>
          )}
        </Space>
      </Modal>
    </>
  );
}
