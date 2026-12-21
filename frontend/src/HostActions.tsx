import { useEffect, useState } from "react";
import { Alert, Input, Modal, Space, message } from "antd";
import axios from "axios";
import {
  hostEndpoint,
  restoreHostSearchFocus,
  type HostAction,
  type SearchHost,
} from "./HostSearch";

export function inventoryHost(row: Record<string, any>): SearchHost {
  const tags: string[] = row.tags || [];
  return {
    id: row.name,
    aliases: row.aliases || [],
    host: row.host_name || row.aliases?.[0] || "",
    port: row.port,
    users: (row.users || []).map((user: { user: string }) => user.user),
    source: tags.find((tag) => tag.startsWith("source:"))?.slice(7),
    tags,
    archived: tags.includes("archived"),
  };
}

export function HostSelection({ rows }: { rows: SearchHost[] }) {
  return (
    <ul className="host-action-selection">
      {rows.map((row) => (
        <li key={row.id}>
          <strong>{row.aliases.join(" · ")}</strong> ·{" "}
          <code>{hostEndpoint(row)}</code>
          {row.users.length > 0 && ` · ${row.users.join(", ")}`}
          {row.source && ` · ${row.source}`}
        </li>
      ))}
    </ul>
  );
}

export function ArchiveHostsDialog({
  action,
  rows,
  busy,
  error,
  close,
  apply,
}: {
  action?: HostAction;
  rows: SearchHost[];
  busy?: boolean;
  error?: string;
  close: () => void;
  apply: () => void;
}) {
  const restoring = action?.kind === "restore";
  return (
    <Modal
      open={restoring || action?.kind === "archive"}
      title={restoring ? "還原 Host" : "封存 Host"}
      afterClose={restoreHostSearchFocus}
      okText={restoring ? "確認還原" : "確認封存"}
      cancelText="取消"
      okButtonProps={{
        "aria-label": restoring ? "確認還原" : "確認封存",
        danger: !restoring,
        disabled: !rows.length,
      }}
      confirmLoading={busy}
      maskClosable={false}
      keyboard={!busy}
      closable={!busy}
      onCancel={() => {
        if (!busy) close();
      }}
      onOk={apply}
    >
      <p>
        {restoring
          ? "選取的項目會回到使用中。"
          : "選取的項目會移到「已封存」，可從搜尋中還原。"}
      </p>
      <HostSelection rows={rows} />
      {error && <Alert type="error" title={error} />}
    </Modal>
  );
}

type Values = {
  alias: string;
  host_name: string | null;
  ssh_user: string | null;
  ssh_port: number | null;
  identity_file: string | null;
  proxy_jump: string | null;
};
const fields = [
  ["alias", "別名"],
  ["host_name", "HostName / IP"],
  ["ssh_user", "使用者"],
  ["ssh_port", "連接埠"],
  ["identity_file", "IdentityFile"],
  ["proxy_jump", "ProxyJump"],
] as const;

export function WebHostActions({
  action,
  rows,
  close,
  refresh,
}: {
  action?: HostAction;
  rows: SearchHost[];
  close: () => void;
  refresh: () => Promise<void>;
}) {
  const [previous, setPrevious] = useState<Values>();
  const [form, setForm] = useState<Record<string, string>>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const editing = action?.kind === "edit";
  const merging = action?.kind === "merge";
  const selected =
    action?.ids.flatMap((id) => rows.filter((row) => row.id === id)) || [];
  const archived = selected.some((row) => row.archived);
  const anchor = action?.ids[0];

  useEffect(() => {
    setForm(undefined);
    setPrevious(undefined);
    setError("");
    if ((!editing && !merging) || !anchor) return;
    const controller = new AbortController();
    axios
      .get<Values>("/api/ssh-hosts/entry", {
        params: { id: anchor },
        signal: controller.signal,
      })
      .then(({ data }) => {
        if (controller.signal.aborted) return;
        setPrevious(data);
        setForm({
          ...Object.fromEntries(
            fields.map(([key]) => [key, String(data[key] ?? "")]),
          ),
          host_name: data.host_name ?? data.alias,
        });
      })
      .catch(() => {
        if (!controller.signal.aborted)
          setError("無法載入主機欄位。請重新整理清單後再試。");
      });
    return () => controller.abort();
  }, [editing, merging, anchor]);

  async function apply() {
    if (!action || busy || selected.length !== action.ids.length) return;
    setError("");
    setBusy(true);
    try {
      if (action.kind === "archive" || action.kind === "restore") {
        await axios.post("/api/ssh-hosts/archive", {
          ids: action.ids,
          archived: action.kind === "archive",
        });
      } else if (form && previous) {
        const values = {
          alias: form.alias.trim(),
          host_name: form.host_name.trim(),
          ssh_user: form.ssh_user.trim() || null,
          ssh_port: form.ssh_port ? Number(form.ssh_port) : null,
          identity_file: form.identity_file.trim() || null,
          proxy_jump: form.proxy_jump.trim() || null,
        };
        if (
          !values.alias ||
          !values.host_name ||
          (values.ssh_port !== null &&
            (!Number.isInteger(values.ssh_port) ||
              values.ssh_port < 1 ||
              values.ssh_port > 65535))
        ) {
          setError("請填寫別名、主機與有效的埠號。");
          return;
        }
        if (editing) {
          await axios.put(
            "/api/ssh-hosts/entry",
            { previous, edited: values },
            { params: { id: anchor } },
          );
        } else {
          await axios.post("/api/ssh-hosts/merge", {
            ids: action.ids,
            merged: values,
          });
        }
      } else return;
      await refresh();
      close();
      message.success(
        {
          edit: "已儲存 Host",
          merge: "已合併 Host",
          archive: "已封存 Host",
          restore: "已還原 Host",
        }[action.kind],
      );
    } catch (err) {
      setError(
        axios.isAxiosError(err)
          ? err.response?.data?.error || "更新失敗，請重試。"
          : "更新失敗，請重試。",
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <ArchiveHostsDialog
        action={action}
        rows={selected}
        busy={busy}
        close={close}
        error={error}
        apply={apply}
      />
      <Modal
        title={merging ? "合併 SSH Host 預覽" : "編輯 SSH Host"}
        open={editing || merging}
        afterClose={restoreHostSearchFocus}
        okText={merging ? "確認合併" : "儲存修改"}
        cancelText="取消"
        onCancel={() => {
          if (!busy) close();
        }}
        onOk={apply}
        confirmLoading={busy}
        maskClosable={false}
        keyboard={!busy}
        closable={!busy}
        okButtonProps={{
          "aria-label": merging ? "確認合併" : "儲存修改",
          disabled: !form || archived || selected.length !== action?.ids.length,
        }}
      >
        <HostSelection rows={selected} />
        {merging && (
          <p>確認這些是你要合併的設定。確認後會建立下列設定並封存原項目。</p>
        )}
        {editing && (
          <p>
            {archived
              ? "請先還原這筆 Host 才能編輯。"
              : "變更連線欄位時，原紀錄會移到封存，以保留既有盤點證據。"}
          </p>
        )}
        {!form && !error && <p role="status">載入欄位中…</p>}
        {form && (
          <Space orientation="vertical" style={{ width: "100%" }}>
            {fields.map(([key, label]) => (
              <label key={key} style={{ display: "block" }}>
                {label}
                <Input
                  value={form[key]}
                  placeholder={key === "ssh_port" ? "22" : undefined}
                  disabled={archived || busy}
                  onChange={(event) =>
                    setForm({ ...form, [key]: event.target.value })
                  }
                />
              </label>
            ))}
          </Space>
        )}
        {error && <Alert type="error" title={error} />}
      </Modal>
    </>
  );
}
