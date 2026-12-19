import { useEffect, useState } from "react";
import {
  Button,
  Card,
  ConfigProvider,
  Input,
  Modal,
  Space,
  Typography,
  message,
} from "antd";
import Center from "./Center";
import type { Entry } from "./catalog";
type Status = {
  status: string;
  paired: boolean;
  paused: boolean;
  path: string;
};
declare global {
  interface Window {
    netward?: {
      ai: (
        action: "pair" | "status" | "merge",
        value?: unknown,
      ) => Promise<{ status: number; id?: string; picks?: unknown }>;
      read: (revision?: number) => Promise<any>;
      save: (base: number, rows: Entry[]) => Promise<boolean>;
      online: () => Promise<void>;
      pair: (code: string) => Promise<void>;
      status: () => Promise<Status>;
      pause: (flag: boolean) => Promise<void>;
    };
  }
}
export default function Desktop() {
  const app = window.netward!;
  const [status, display] = useState<Status>();
  const [open, show] = useState(false);
  const [code, input] = useState("");
  const [busy, loading] = useState(false);
  useEffect(() => {
    const check = () => app.status().then(display);
    void check();
    const timer = setInterval(check, 5000);
    return () => clearInterval(timer);
  }, [app]);
  return (
    <ConfigProvider theme={{ token: { colorPrimary: "#0068cf" } }}>
      <main style={{ padding: "24px 32px", maxWidth: 1450, margin: "auto" }}>
        <Card size="small">
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
            }}
          >
            <Typography.Title level={4} style={{ margin: 0 }}>
              Netward · 本機工作區
            </Typography.Title>
            <Space>
              {status?.status}
              <Button onClick={() => show(true)}>裝置同步</Button>
              <Button type="primary" onClick={() => app.online()}>
                開啟網站登入
              </Button>
            </Space>
          </div>
        </Card>
        <Center demo={false} />
        <Modal
          title="從正式站接收設定"
          open={open}
          footer={null}
          onCancel={() => {
            input("");
            show(false);
          }}
        >
          <p>
            在 netward.yihua.app
            登入後，選擇「配對裝置」建立一次性配對碼。只接收正式站的發布版，不上傳本機草稿。App
            開啟時每分鐘更新，關閉即停止。
          </p>
          <p>
            僅支援靜態端點及簡單跳板，含備援時請使用 CLI。配對不會修改原本 SSH
            主檔。請核對後才手動 Include 以下片段。
          </p>
          <Typography.Paragraph copyable>{status?.path}</Typography.Paragraph>
          {status?.paired ? (
            <Button
              onClick={async () => {
                await app.pause(!status.paused);
                display(await app.status());
              }}
            >
              {status.paused ? "繼續同步" : "暫停同步"}
            </Button>
          ) : (
            <Space>
              <Input.Password
                placeholder="貼上一次性配對碼"
                autoComplete="off"
                value={code}
                onChange={(e) => input(e.target.value)}
              />
              <Button
                loading={busy}
                onClick={async () => {
                  loading(true);
                  try {
                    await app.pair(code.trim());
                    display(await app.status());
                    show(false);
                  } catch {
                    message.error(
                      "請確認配對碼、專用檔案是否已存在及系統加密權限",
                    );
                  } finally {
                    input("");
                    loading(false);
                  }
                }}
              >
                配對
              </Button>
            </Space>
          )}
        </Modal>
      </main>
    </ConfigProvider>
  );
}
