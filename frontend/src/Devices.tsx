import { useEffect, useState } from "react";
import axios from "axios";
import {
  Alert,
  Button,
  Card,
  Input,
  Modal,
  Popconfirm,
  Space,
  Tag,
  Typography,
  message,
} from "antd";

type Device = {
  id: string;
  name: string;
  revision: number;
  status: string;
  seen: string | null;
  expires: number;
};
const labels: Record<string, string> = {
  pending: "等待配對",
  paired: "已配對，等待啟動",
  routing_disabled: "需允許備援",
  write_failed: "寫入失敗",
  invalid: "版本或設定異常",
  local_change: "本機檔案有變動，已暫停覆寫",
};
export default function Devices({ live }: { live: number }) {
  const [devices, set] = useState<Device[]>([]);
  const [failed, fail] = useState(false);
  const [open, show] = useState(false);
  const [name, rename] = useState("");
  const [code, display] = useState("");
  const [busy, working] = useState(false);
  const refresh = async () => {
    try {
      const { data } = await axios.get("/api/devices");
      set(data);
      fail(false);
    } catch {
      fail(true);
    }
  };
  useEffect(() => {
    void refresh();
    const timer = setInterval(refresh, 5000);
    return () => clearInterval(timer);
  }, []);
  const create = async () => {
    working(true);
    try {
      const { data } = await axios.post("/api/devices", { name });
      display(data.code);
      await refresh();
    } catch (e: any) {
      message.error(
        e.response?.status === 409
          ? "裝置名稱已使用，請更名或撤銷舊配對"
          : "配對碼建立失敗",
      );
    } finally {
      working(false);
    }
  };
  const close = () => {
    show(false);
    display("");
    rename("");
  };
  const command = "netward auto --directory ~/.netward/" + name;
  return (
    <Card
      title="背景自動同步"
      extra={
        <Button type="primary" onClick={() => show(true)}>
          配對裝置
        </Button>
      }
    >
      {failed && (
        <Alert type="warning" title="無法更新裝置狀態，顯示上次回報" />
      )}
      <Typography.Paragraph type="secondary">
        每 5 秒更新回報。只有發布後才會同步。裝置離線時沿用上次成功版本。
      </Typography.Paragraph>
      {!devices.length && (
        <p>尚無裝置。先建立配對碼，再到要接收設定的電腦啟動同步。</p>
      )}
      {devices.map((d) => {
        const expired = d.expires * 1000 <= Date.now();
        const age = d.seen
          ? Date.now() - Date.parse(d.seen.replace(" ", "T") + "Z")
          : 0;
        const status = expired
          ? "已過期"
          : labels[d.status] ||
            (age > 180000
              ? "超過 3 分鐘未回報"
              : !live
                ? "等待首次發布"
                : d.revision === live
                  ? "已同步"
                  : "等待更新");
        return (
          <div
            key={d.id}
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              paddingBlock: 10,
              borderTop: "1px solid #eee",
            }}
          >
            <Space wrap>
              <strong>{d.name}</strong>
              <Tag color={status === "已同步" ? "green" : "orange"}>
                {status}
              </Tag>
              {d.revision > 0 && <Tag>v{d.revision}</Tag>}
              <Typography.Text type="secondary">
                {d.seen ? "最後回報 " + d.seen + " UTC" : "尚未回報"} · 到期{" "}
                {new Date(d.expires * 1000).toLocaleDateString()}
              </Typography.Text>
            </Space>
            <Popconfirm
              title="撤銷後無法再拉取，已下載的檔案仍會保留。"
              okText="撤銷"
              cancelText="取消"
              onConfirm={async () => {
                try {
                  await axios.delete("/api/devices/" + d.id);
                  await refresh();
                } catch {
                  message.error("撤銷失敗");
                }
              }}
            >
              <Button type="text" danger>
                撤銷
              </Button>
            </Popconfirm>
          </div>
        );
      })}
      <Modal
        title="配對新裝置"
        open={open}
        onCancel={close}
        footer={null}
        width={670}
      >
        {!code ? (
          <Space orientation="vertical" style={{ width: "100%" }}>
            <p>
              請給這台電腦一個容易辨認的名稱。配對後可讀取此帳號所有已發布的有效主機設定，不能編輯或發布。授權有效
              90 天。
            </p>
            <Input
              value={name}
              placeholder="例如 macbook-home"
              onChange={(e) => rename(e.target.value)}
              maxLength={64}
            />
            <Button
              type="primary"
              disabled={!/^[A-Za-z0-9_][A-Za-z0-9_.-]*$/.test(name)}
              loading={busy}
              onClick={create}
            >
              建立配對碼
            </Button>
          </Space>
        ) : (
          <>
            <Alert
              type="warning"
              title="一次性配對碼僅顯示於此，有效 10 分鐘。請勿貼入指令列或傳給他人。"
            />
            <Typography.Paragraph
              copyable
              style={{ overflowWrap: "anywhere", marginBlock: 12 }}
            >
              {code}
            </Typography.Paragraph>
            <p>
              1. 在裝有 Netward
              的電腦上執行。出現提示後再貼上配對碼。已核對備援端點時可在指令末尾加
              --allow-routing。
            </p>
            <Typography.Paragraph code copyable>
              {command + " pair --server " + location.origin}
            </Typography.Paragraph>
            <p>
              2. 啟動背景同步，預設每分鐘檢查一次。停止時將 start 改為 stop。
            </p>
            <Typography.Paragraph code copyable>
              {command + " start"}
            </Typography.Paragraph>
            <p>
              3. 核對專用片段和本機設定順序後，再於 OpenSSH
              設定加入以下單一引用。
            </p>
            <Typography.Paragraph code copyable>
              {"Include ~/.netward/" + name + "/netward.conf"}
            </Typography.Paragraph>
            {location.hostname === "127.0.0.1" && (
              <Alert
                type="info"
                title="目前是本機介面，此網址只能在同一台電腦配對。"
              />
            )}
            <Button onClick={close}>關閉</Button>
          </>
        )}
      </Modal>
    </Card>
  );
}
