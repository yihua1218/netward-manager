import { useState } from "react";
import { Alert, Button, Input, Modal, Space, message } from "antd";
import type { Entry } from "./catalog";
import { mergeRows, plan } from "./mergePlan";
export default function Merge({
  rows,
  apply,
  disabled,
}: {
  rows: Entry[];
  apply: (next: Entry[]) => void;
  disabled: boolean;
}) {
  const [open, toggle] = useState(false);
  const [key, setKey] = useState("");
  const [model, setModel] = useState("gpt-4.1-mini");
  const [endpoint, setEndpoint] = useState(
    "https://api.openai.com/v1/chat/completions",
  );
  const [busy, working] = useState(false);
  const [error, fail] = useState("");
  const { groups, candidates } = plan(rows);
  const close = () => {
    setKey("");
    toggle(false);
    fail("");
  };
  async function run(ai: boolean) {
    working(true);
    fail("");
    try {
      let picks: unknown = undefined;
      if (ai && candidates.length) {
        const url = new URL(endpoint);
        if (
          url.protocol !== "https:" ||
          url.username ||
          url.password ||
          url.search ||
          url.hash
        )
          throw Error("請使用無帳密或參數的 HTTPS Endpoint");
        if (!key.trim() || !model.trim()) throw Error("請輸入 Model 和 Key");
        const res = await fetch(url, {
          method: "POST",
          redirect: "error",
          credentials: "omit",
          referrerPolicy: "no-referrer",
          signal: AbortSignal.timeout(45000),
          headers: {
            "Content-Type": "application/json",
            Authorization: "Bearer " + key.trim(),
          },
          body: JSON.stringify({
            model: model.trim(),
            store: false,
            response_format: { type: "json_object" },
            messages: [
              {
                role: "system",
                content:
                  'Select one primary SSH profile per group in input order. Return only JSON {"picks":[integer IDs]}. IDs must come from the choices of the respective group. Labels are opaque equality markers, null means unspecified. Prefer the first entry for OpenSSH precedence, favor frequently repeated fully specified profiles when the first lacks an explicit account or port. Never invent IDs. All other distinct profiles will be kept as alternative aliases.',
              },
              { role: "user", content: JSON.stringify(candidates) },
            ],
          }),
        });
        if (!res.ok)
          throw Error("模型服務回應 HTTP " + res.status + "，未變更資料");
        picks = JSON.parse((await res.json()).choices[0].message.content).picks;
        if (!Array.isArray(picks)) throw Error("模型未回傳有效選擇");
      }
      const result = mergeRows(rows, picks);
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
        e instanceof Error && /^(請使用|請輸入|模型)/.test(e.message)
          ? e.message
          : "無法完成模型請求，請檢查 Endpoint、CORS 和模型支援。資料未變更。",
      );
    } finally {
      working(false);
    }
  }
  return (
    <>
      <Button disabled={disabled} onClick={() => toggle(true)}>
        AI 自動整理
      </Button>
      <Modal
        width={650}
        open={open}
        onCancel={close}
        closable={!busy}
        maskClosable={false}
        keyboard={!busy}
        title="自動合併重複設定"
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
          <label>
            Endpoint（完整 Chat Completions URL）
            <Input
              value={endpoint}
              onChange={(e) => {
                setEndpoint(e.target.value);
                setKey("");
              }}
            />
          </label>
          <label>
            Model
            <Input value={model} onChange={(e) => setModel(e.target.value)} />
          </label>
          <label>
            API Key
            <Input.Password
              autoComplete="off"
              value={key}
              onChange={(e) => setKey(e.target.value)}
              placeholder="只用於這次請求，關閉即清除"
            />
          </label>
          <p>
            點 AI 按鈕會由此裝置直接將 Key 和匿名候選送至指定
            Endpoint，可能產生費用。請確認你信任此服務。只傳欄位相等關係、出現順序及次數，不傳實際主機、帳號、IP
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
              disabled={!candidates.length || !key || !model}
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
        </Space>
      </Modal>
    </>
  );
}
