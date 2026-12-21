import { useEffect, useId, useRef, useState } from "react";
import { SearchOutlined } from "@ant-design/icons";
import { Button, Input, Modal } from "antd";
import type { InputRef } from "antd";
import "./host-search.css";

export type SearchHost = {
  id: string;
  aliases: string[];
  host: string;
  port?: number | null;
  users: string[];
  tags: string[];
  source?: string;
  archived: boolean;
};

export function hostEndpoint(row: Pick<SearchHost, "host" | "port">) {
  const host =
    row.host.includes(":") && !row.host.startsWith("[")
      ? `[${row.host}]`
      : row.host;
  return `${host}:${row.port ?? 22}`;
}

export function matchesHost(row: SearchHost, query: string) {
  const fields = [
    ...row.aliases,
    row.host,
    hostEndpoint(row),
    ...row.users,
    ...row.tags,
    row.source ?? "",
  ].map((field) => field.toLowerCase());
  return query
    .toLowerCase()
    .trim()
    .split(/\s+/)
    .every((word) => fields.some((field) => field.includes(word)));
}

export function restoreHostSearchFocus() {
  const field = document.querySelector<HTMLInputElement>(
    ".host-search-modal input[role=combobox]",
  );
  if (field?.getClientRects().length) field.focus({ preventScroll: true });
}

export type HostAction = {
  kind: "edit" | "merge" | "archive" | "restore";
  ids: string[];
};

export default function HostSearch({
  rows,
  scope,
  onAction,
  actionOpen,
  ready = true,
}: {
  rows: SearchHost[];
  scope: string;
  onAction: (action: HostAction) => void;
  actionOpen: boolean;
  ready?: boolean;
}) {
  const listId = useId();
  const input = useRef<InputRef>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [archived, showArchived] = useState(false);
  const [cursor, setCursor] = useState(0);
  const [selected, setSelected] = useState<string[]>([]);
  const matching = rows.filter(
    (row) => row.archived === archived && matchesHost(row, query),
  );
  const visible = matching.slice(0, 100);
  const current = Math.min(cursor, visible.length - 1);
  const row = visible[current];
  const ids = selected.filter((id) =>
    rows.some((item) => item.id === id && item.archived === archived),
  );

  useEffect(() => {
    const shortcut = (event: KeyboardEvent) => {
      if (
        !(event.metaKey || event.ctrlKey) ||
        event.altKey ||
        event.shiftKey ||
        event.key.toLowerCase() !== "k"
      )
        return;
      const dialog = Array.from(
        document.querySelectorAll('[role="dialog"][aria-modal="true"]'),
      ).some((node) => node.getClientRects().length > 0);
      if (actionOpen || (!open && dialog)) return;
      event.preventDefault();
      if (open) input.current?.focus();
      else setOpen(true);
    };
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [open, actionOpen]);

  useEffect(() => {
    if (open) input.current?.focus({ preventScroll: true });
  }, [open]);
  useEffect(() => {
    if (open && current >= 0)
      document
        .getElementById(`${listId}-${current}`)
        ?.scrollIntoView({ block: "nearest" });
  }, [open, current, listId, query]);

  function toggle(id: string) {
    setSelected(
      ids.includes(id) ? ids.filter((key) => key !== id) : [...ids, id],
    );
    input.current?.focus({ preventScroll: true });
  }

  const shortcut = /Mac|iPhone|iPad/.test(navigator.platform)
    ? "⌘ K"
    : "Ctrl K";
  return (
    <>
      <Button
        ref={trigger}
        className="host-search-trigger"
        icon={<SearchOutlined />}
        onClick={() => setOpen(true)}
        aria-keyshortcuts="Meta+K Control+K"
      >
        搜尋 Host <kbd>{shortcut}</kbd>
      </Button>
      <Modal
        className="host-search-modal"
        title="搜尋 Host"
        width={680}
        open={open}
        style={{ top: 72 }}
        footer={null}
        keyboard={!actionOpen}
        maskClosable={!actionOpen}
        focusable={{ focusTriggerAfterClose: false }}
        afterOpenChange={(shown) =>
          shown ? input.current?.focus() : trigger.current?.focus()
        }
        onCancel={() => {
          if (!actionOpen) setOpen(false);
        }}
      >
        <div className="host-search-toolbar">
          <span>{scope}</span>
          <div role="group" aria-label="搜尋範圍">
            <Button
              type={!archived ? "primary" : "default"}
              onClick={() => {
                showArchived(false);
                setSelected([]);
                setCursor(0);
                input.current?.focus();
              }}
            >
              使用中
            </Button>
            <Button
              type={archived ? "primary" : "default"}
              onClick={() => {
                showArchived(true);
                setSelected([]);
                setCursor(0);
                input.current?.focus();
              }}
            >
              已封存
            </Button>
          </div>
        </div>
        <Input
          ref={input}
          size="large"
          prefix={<SearchOutlined />}
          placeholder="別名、HostName / IP、使用者或標籤"
          role="combobox"
          aria-label="搜尋條件"
          aria-expanded={open}
          aria-autocomplete="list"
          aria-controls={listId}
          aria-activedescendant={row ? `${listId}-${current}` : undefined}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setCursor(0);
          }}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || !visible.length) return;
            if (["ArrowDown", "ArrowUp", "Enter"].includes(event.key))
              event.preventDefault();
            if (event.key === "ArrowDown")
              setCursor((current + 1) % visible.length);
            if (event.key === "ArrowUp")
              setCursor((current + visible.length - 1) % visible.length);
            if (event.key === "Enter" && event.shiftKey) toggle(row.id);
            if (event.key === "Enter" && !event.shiftKey)
              onAction({ kind: "edit", ids: [row.id] });
          }}
        />
        <div
          id={listId}
          className="host-search-results"
          role="listbox"
          aria-label="Host 搜尋結果"
          aria-multiselectable="true"
        >
          {visible.map((item, i) => (
            <div
              key={item.id}
              id={`${listId}-${i}`}
              role="option"
              aria-selected={ids.includes(item.id)}
              className={`host-search-result${i === current ? " current" : ""}`}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => {
                setCursor(i);
                onAction({ kind: "edit", ids: [item.id] });
              }}
            >
              <span
                className="host-search-check"
                aria-hidden="true"
                title="選取 Host"
                onClick={(event) => {
                  event.stopPropagation();
                  setCursor(i);
                  toggle(item.id);
                }}
              >
                {ids.includes(item.id) ? "✓" : ""}
              </span>
              <span className="host-search-host">
                <strong>{item.aliases.join(" · ")}</strong>
                <small>
                  {[item.users.join(", "), item.source, item.tags.join(" · ")]
                    .filter(Boolean)
                    .join(" / ")}
                </small>
              </span>
              <code>{hostEndpoint(item)}</code>
            </div>
          ))}
          {!visible.length && (
            <p className="host-search-empty" role="status">
              {ready ? "沒有符合的 Host" : "等待載入 Host 資料"}
            </p>
          )}
        </div>
        <div className="host-search-footer">
          <span aria-live="polite">
            {matching.length > 100
              ? `顯示前 100 筆／共 ${matching.length} 筆`
              : `${matching.length} 筆`}{" "}
            · 已選 {ids.length} 筆
          </span>
          <div>
            {ids.length > 0 && (
              <Button
                type="text"
                onClick={() => {
                  setSelected([]);
                  input.current?.focus();
                }}
              >
                取消選取
              </Button>
            )}
            <Button
              disabled={archived || ids.length < 2 || ids.length > 100}
              onClick={() => onAction({ kind: "merge", ids })}
            >
              合併預覽
            </Button>
            <Button
              disabled={!ids.length && !row}
              onClick={() =>
                onAction({
                  kind: archived ? "restore" : "archive",
                  ids: ids.length ? ids : [row.id],
                })
              }
            >
              {archived ? "還原" : "封存"}
            </Button>
          </div>
        </div>
        <div className="host-search-keys">
          ↑ ↓ 移動　↵ 編輯　Shift + ↵ 選取　Esc 關閉
        </div>
      </Modal>
    </>
  );
}
