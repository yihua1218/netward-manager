import { useEffect, useState } from "react";
import {
  Alert,
  Button,
  Card,
  Collapse,
  ConfigProvider,
  Descriptions,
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
  paused?: boolean;
  path: string;
  revision?: number;
  lastReceivedAt?: string;
};

function syncNotice(
  status: Status | undefined,
  pairing: boolean,
  pairError: boolean,
  statusError: boolean,
) {
  if (pairing)
    return {
      type: "info",
      title: "配對中",
      description: "正在連線到網站。請稍候。",
    } as const;
  if (pairError)
    return {
      type: "error",
      title: "配對失敗",
      description:
        "請回網站取得新的配對碼再試一次。若仍失敗，請在進階查看可能原因。",
    } as const;
  if (statusError)
    return {
      type: "warning",
      title: "暫時無法讀取同步狀態",
      description: "App 會自動重新查詢。",
    } as const;
  if (!status) return { type: "info", title: "正在讀取同步狀態" } as const;
  if (!status.paired) {
    if (status.status === "授權已撤銷或過期")
      return {
        type: "warning",
        title: status.status,
        description: "請依下方步驟重新配對。",
      } as const;
    if (status.status === "無法開啟裝置憑證")
      return {
        type: "warning",
        title: status.status,
        description: "請確認系統加密服務可用，再重新開啟 App。",
      } as const;
    return {
      type: "info",
      title: "尚未配對",
      description: "可以先略過，之後再從「裝置同步」回到這裡。",
    } as const;
  }
  if (status.paused)
    return {
      type: "warning",
      title: "已暫停同步",
      description: "已下載的檔案會保留。選擇「繼續同步」即可恢復接收更新。",
    } as const;
  if (status.status.startsWith("已同步"))
    return {
      type: "success",
      title: "已接收設定",
      description: "App 開啟時，每分鐘檢查更新。",
    } as const;
  if (status.status === "等待首次發布" || status.status === "尚未配對")
    return {
      type: "info",
      title: "已配對，等待接收設定",
      description: "請確認網站已有正式發佈的設定。App 開啟時，每分鐘檢查更新。",
    } as const;
  const description = {
    "本機有修改，已暫停覆寫":
      "請先核對專用設定檔中的本機修改，再等待 App 重新檢查。",
    "備援版需使用有允許選路的 CLI": "這個版本含有備援連線，請查看進階說明。",
    "不支援的設定或本機目錄，保留舊版": "請查看進階中的支援範圍與檔案位置。",
    "同步失敗，稍後重試": "請確認網路連線。App 會自動重試。",
  }[status.status];
  return { type: "warning", title: status.status, description } as const;
}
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
  const [pairing, setPairing] = useState(false);
  const [pairError, setPairError] = useState(false);
  const [statusError, setStatusError] = useState(false);
  const [pauseBusy, setPauseBusy] = useState(false);
  const [messageApi, messageHolder] = message.useMessage();
  const refreshStatus = async () => {
    try {
      const next = await app.status();
      display(next);
      setStatusError(false);
      return next;
    } catch {
      setStatusError(true);
    }
  };
  useEffect(() => {
    void refreshStatus();
    const timer = setInterval(refreshStatus, 5000);
    return () => clearInterval(timer);
  }, [app]);

  const close = () => {
    input("");
    show(false);
  };
  const openWebsite = async () => {
    try {
      await app.online();
    } catch {
      void messageApi.error("無法開啟瀏覽器，請手動前往 netward.yihua.app。");
    }
  };
  const pair = async () => {
    const trimmed = code.trim();
    if (!trimmed || pairing) return;
    setPairing(true);
    setPairError(false);
    input("");
    try {
      await app.pair(trimmed);
    } catch {
      setPairError(true);
    } finally {
      await refreshStatus();
      setPairing(false);
    }
  };
  const togglePause = async () => {
    if (!status?.paired || pauseBusy) return;
    const paused = !status.paused;
    setPauseBusy(true);
    try {
      await app.pause(paused);
      const next = await refreshStatus();
      if (next?.paired && Boolean(next.paused) !== paused)
        void messageApi.warning("同步狀態尚未切換，請稍候再試。");
    } catch {
      void messageApi.error("無法切換同步狀態，請稍後再試。");
      await refreshStatus();
    } finally {
      setPauseBusy(false);
    }
  };
  const notice = syncNotice(
    status,
    pairing,
    pairError && !status?.paired,
    statusError,
  );
  const received = Boolean(status?.revision && status.revision > 0);
  const filePath = (path: string) => (
    <Typography.Text
      copyable={{ tooltips: ["複製路徑", "已複製"] }}
      style={{ overflowWrap: "anywhere" }}
    >
      {path}
    </Typography.Text>
  );
  return (
    <ConfigProvider theme={{ token: { colorPrimary: "#0068cf" } }}>
      {messageHolder}
      <main style={{ padding: "24px 32px", maxWidth: 1450, margin: "auto" }}>
        <Card size="small">
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
            }}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
              <img
                className="brand-mark"
                src={`${import.meta.env.BASE_URL}brand-icon.png`}
                alt=""
                width={28}
                height={28}
              />
              <Typography.Title level={4} style={{ margin: 0 }}>
                Netward · 本機工作區
              </Typography.Title>
            </div>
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
          width={600}
          onCancel={close}
          footer={
            <Button onClick={close}>
              {status?.paired || pairing ? "關閉" : "稍後再說"}
            </Button>
          }
        >
          <Space orientation="vertical" size="middle" style={{ width: "100%" }}>
            <Typography.Text>
              讓這台電腦接收網站上正式發佈的 SSH 設定。App 只下載已發佈的版本，
              本機草稿留在這台電腦，原本的 SSH 設定檔也會維持原樣。
            </Typography.Text>
            <div aria-live="polite" aria-atomic="true">
              <Alert showIcon {...notice} />
            </div>
            {status?.paired && !pairing && (
              <>
                {received && (
                  <Descriptions size="small" column={1} bordered>
                    <Descriptions.Item label="接收位置">
                      {filePath(status.path)}
                    </Descriptions.Item>
                    <Descriptions.Item label="最近更新">
                      {status.lastReceivedAt
                        ? new Date(status.lastReceivedAt).toLocaleString(
                            "zh-TW",
                          )
                        : "未記錄"}
                    </Descriptions.Item>
                    <Descriptions.Item label="已接收版本">
                      v{status.revision}
                    </Descriptions.Item>
                  </Descriptions>
                )}
                <Button
                  loading={pauseBusy}
                  disabled={statusError}
                  onClick={togglePause}
                >
                  {status.paused ? "繼續同步" : "暫停同步"}
                </Button>
              </>
            )}
            {!status?.paired && status && (
              <form
                onSubmit={(event) => {
                  event.preventDefault();
                  void pair();
                }}
              >
                <Space orientation="vertical" style={{ width: "100%" }}>
                  <Typography.Text strong>
                    1. 到網站取得一次性配對碼
                  </Typography.Text>
                  <Typography.Text>
                    登入 netward.yihua.app，在「背景自動同步」選擇「配對裝置」，
                    輸入裝置名稱後按「建立配對碼」。
                  </Typography.Text>
                  <Button onClick={openWebsite} disabled={pairing}>
                    開啟網站
                  </Button>
                  <Typography.Text strong>
                    <label htmlFor="desktop-pair-code">
                      2. 回 App 貼上一次性配對碼
                    </label>
                  </Typography.Text>
                  <Input.Password
                    id="desktop-pair-code"
                    placeholder="貼上一次性配對碼"
                    autoComplete="off"
                    spellCheck={false}
                    value={code}
                    disabled={pairing || statusError}
                    onChange={(e) => input(e.target.value)}
                  />
                  <Button
                    type="primary"
                    htmlType="submit"
                    loading={pairing}
                    disabled={!code.trim() || statusError}
                  >
                    配對並接收設定
                  </Button>
                </Space>
              </form>
            )}
            <Collapse
              size="small"
              items={[
                {
                  key: "advanced",
                  label: "進階設定與疑難排解",
                  children: (
                    <Space orientation="vertical">
                      <Typography.Text>
                        App 關閉時會停止檢查更新。Desktop
                        支援固定連線位址與簡單跳板， 包含備援連線的版本請使用
                        CLI 並啟用選路。
                      </Typography.Text>
                      <Typography.Text>
                        如要讓 OpenSSH
                        使用下載的設定，請先核對專用設定檔及讀取順序， 再於原有
                        SSH 設定檔手動加入 Include 指令，指向下列路徑。
                      </Typography.Text>
                      {status?.path && filePath(status.path)}
                      <Typography.Text>
                        若新碼仍無法配對，請確認專用設定檔是否已存在，以及系統加密功能是否可用。
                      </Typography.Text>
                    </Space>
                  ),
                },
              ]}
            />
          </Space>
        </Modal>
      </main>
    </ConfigProvider>
  );
}
