import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  Badge,
  Button,
  Card,
  Col,
  ConfigProvider,
  Input,
  Layout,
  Menu,
  Row,
  Space,
  Statistic,
  Table,
  Tabs,
  Tag,
  Typography,
  message,
} from 'antd';
import {
  ApiOutlined,
  BranchesOutlined,
  CheckCircleOutlined,
  CloudServerOutlined,
  CodeOutlined,
  DashboardOutlined,
  KeyOutlined,
  LockOutlined,
  LoginOutlined,
  LogoutOutlined,
  PartitionOutlined,
  ReloadOutlined,
  SafetyCertificateOutlined,
  SettingOutlined,
} from '@ant-design/icons';
import axios from 'axios';
import { useAuth } from './AuthContext';

const { Header, Content, Footer } = Layout;
const { Title, Paragraph, Text } = Typography;

type ValidationIssue = { severity: string; code: string; message: string };
type Inventory = {
  networks: Array<{ name: string; description?: string; tags?: string[] }>;
  routers: Array<Record<string, any>>;
  hosts: Array<Record<string, any>>;
  identities: Array<Record<string, any>>;
  vpn_profiles: Array<Record<string, any>>;
  trust_relationships: Array<Record<string, any>>;
};
type Summary = {
  networks: number;
  routers: number;
  hosts: number;
  identities: number;
  vpn_profiles: number;
  trust_relationships: number;
  validation: { issues: ValidationIssue[] };
};
type Settings = {
  settings: Array<{ key: string; value: string; updated_at: string }>;
  backup_runs: Array<{ id: number; status: string; message?: string; started_at: string; finished_at?: string }>;
  database_url: string;
  postgres_backup_configured: boolean;
  postgres_backup_interval_seconds: number;
  smtp_configured: boolean;
  admin_email?: string;
};

const emptyInventory: Inventory = {
  networks: [],
  routers: [],
  hosts: [],
  identities: [],
  vpn_profiles: [],
  trust_relationships: [],
};

const App: React.FC = () => {
  const { user, loading: authLoading, requestMagicLink, verifyToken, logout, authParams } = useAuth();
  const [active, setActive] = useState('dashboard');
  const [inventory, setInventory] = useState<Inventory>(emptyInventory);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [config, setConfig] = useState('');
  const [diff, setDiff] = useState('');
  const [loginEmail, setLoginEmail] = useState('');
  const [loading, setLoading] = useState(false);
  const [loginSending, setLoginSending] = useState(false);
  const [error, setError] = useState('');
  const verificationStarted = useRef(false);

  const load = async () => {
    setLoading(true);
    setError('');
    try {
      const summaryRes = await axios.get('/api/summary');
      setSummary(summaryRes.data);

      if (!user) {
        setInventory(emptyInventory);
        setConfig('');
        setDiff('');
        setSettings(null);
        return;
      }

      const [inventoryRes, previewRes, diffRes] = await Promise.all([
        axios.get('/api/inventory', { params: authParams() }),
        axios.get('/api/config/preview', { params: authParams() }),
        axios.get('/api/config/diff', { params: authParams() }),
      ]);
      setInventory(inventoryRes.data);
      setConfig(previewRes.data.config || '');
      setDiff(diffRes.data.diff || '');

      if (user.role === 'admin') {
        const settingsRes = await axios.get('/api/settings', { params: authParams() });
        setSettings(settingsRes.data);
      } else {
        setSettings(null);
      }
    } catch (err: any) {
      setError(err?.response?.data?.error || 'Unable to load Netward data.');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    document.title = 'Netward Manager | 網境管家';
  }, []);

  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const token = params.get('token');
    if (window.location.pathname === '/login' && token && !verificationStarted.current) {
      verificationStarted.current = true;
      verifyToken(token)
        .then(() => {
          window.history.replaceState({}, '', '/');
          message.success('Successfully logged in.');
        })
        .catch(() => message.error('Invalid or expired login link.'));
    }
  }, [verifyToken]);

  useEffect(() => {
    if (!authLoading) load();
  }, [authLoading, user?.email, user?.role]);

  const initInventory = async () => {
    try {
      await axios.post('/api/init');
      message.success('Inventory initialized.');
      load();
    } catch {
      message.error('Failed to initialize inventory.');
    }
  };

  const handleLogin = async () => {
    if (!loginEmail.trim()) return;
    setLoginSending(true);
    try {
      const res = await requestMagicLink(loginEmail);
      if (res?.status === 'ok_debug') {
        message.info('Magic link logged by server.');
      } else {
        message.success('Magic link sent.');
      }
    } catch {
      message.error('Failed to request login link.');
    } finally {
      setLoginSending(false);
    }
  };

  const issues = summary?.validation?.issues || [];
  const errorCount = issues.filter((i) => i.severity === 'error').length;
  const warningCount = issues.filter((i) => i.severity === 'warning').length;

  const metricCards = useMemo(
    () => [
      { title: 'Networks', value: summary?.networks || 0, icon: <PartitionOutlined /> },
      { title: 'Routers', value: summary?.routers || 0, icon: <CloudServerOutlined /> },
      { title: 'SSH Hosts', value: summary?.hosts || 0, icon: <ApiOutlined /> },
      { title: 'Identities', value: summary?.identities || 0, icon: <KeyOutlined /> },
      { title: 'VPN Profiles', value: summary?.vpn_profiles || 0, icon: <BranchesOutlined /> },
      { title: 'Trust Links', value: summary?.trust_relationships || 0, icon: <SafetyCertificateOutlined /> },
    ],
    [summary],
  );

  const menuItems = [
    { key: 'dashboard', icon: <DashboardOutlined />, label: 'Dashboard' },
    ...(user ? [
      { key: 'inventory', icon: <PartitionOutlined />, label: 'Inventory' },
      { key: 'config', icon: <CodeOutlined />, label: 'SSH Config' },
      { key: 'validation', icon: <CheckCircleOutlined />, label: 'Validation' },
    ] : []),
    ...(user?.role === 'admin' ? [{ key: 'settings', icon: <SettingOutlined />, label: 'Settings' }] : []),
  ];

  return (
    <ConfigProvider
      theme={{
        token: {
          fontFamily: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Helvetica Neue', Arial, sans-serif",
          colorPrimary: '#0071e3',
          borderRadius: 8,
          colorBgLayout: '#f5f5f7',
          colorBgContainer: '#ffffff',
        },
        components: {
          Layout: { headerBg: 'rgba(255,255,255,0.82)' },
          Card: { boxShadowTertiary: '0 4px 12px rgba(0,0,0,0.05)' },
        },
      }}
    >
      <Layout className="app-shell">
        <Header className="topbar">
          <div className="brand">
            <span className="brand-mark"><LockOutlined /></span>
            <span>Netward Manager</span>
          </div>
          <Menu
            mode="horizontal"
            selectedKeys={[active]}
            onClick={(item) => setActive(item.key)}
            style={{ flex: 1, minWidth: 0, borderBottom: 0, background: 'transparent' }}
            items={menuItems}
          />
          {user ? (
            <Space>
              <Tag color={user.role === 'admin' ? 'blue' : 'green'}>{user.role}</Tag>
              <Text className="user-email">{user.email}</Text>
              <Button icon={<LogoutOutlined />} onClick={logout} />
            </Space>
          ) : (
            <Space.Compact className="login-compact">
              <Input
                placeholder="email@example.com"
                value={loginEmail}
                onChange={(event) => setLoginEmail(event.target.value)}
                onPressEnter={handleLogin}
              />
              <Button type="primary" icon={<LoginOutlined />} loading={loginSending} onClick={handleLogin}>
                Login
              </Button>
            </Space.Compact>
          )}
          <Button icon={<ReloadOutlined />} loading={loading} onClick={load} />
        </Header>
        <Content className="content">
          {error && (
            <Alert
              type="warning"
              showIcon
              message="Netward data is not ready"
              description={error}
              action={<Button type="primary" onClick={initInventory}>Initialize</Button>}
              style={{ marginBottom: 18 }}
            />
          )}
          {active === 'dashboard' && (
            <Dashboard
              metrics={metricCards}
              errorCount={errorCount}
              warningCount={warningCount}
              inventory={inventory}
              isGuest={!user}
            />
          )}
          {active === 'inventory' && user && <InventoryView inventory={inventory} />}
          {active === 'config' && user && <ConfigView config={config} diff={diff} />}
          {active === 'validation' && user && <ValidationView issues={issues} />}
          {active === 'settings' && user?.role === 'admin' && <SettingsView settings={settings} onRunBackup={load} email={user.email} />}
        </Content>
        <Footer style={{ textAlign: 'center', background: 'transparent' }}>
          Netward Manager / 網境管家 · guest summary, user inventory, admin settings
        </Footer>
      </Layout>
    </ConfigProvider>
  );
};

function Dashboard({
  metrics,
  errorCount,
  warningCount,
  inventory,
  isGuest,
}: {
  metrics: Array<{ title: string; value: number; icon: React.ReactNode }>;
  errorCount: number;
  warningCount: number;
  inventory: Inventory;
  isGuest: boolean;
}) {
  return (
    <>
      <div className="page-title">
        <Title level={2}>網境管家</Title>
        <Paragraph type="secondary">
          Central inventory for routers, VPN profiles, SSH hosts, identities, and trust relationships.
        </Paragraph>
      </div>
      {isGuest && (
        <Alert
          type="info"
          showIcon
          message="Guest view"
          description="Guests can only see aggregate counts. Login with an email magic link to inspect inventory details."
          style={{ marginBottom: 18 }}
        />
      )}
      <Row gutter={[16, 16]} className="metric-row">
        {metrics.map((metric) => (
          <Col xs={12} md={8} xl={4} key={metric.title}>
            <Card className="soft-card">
              <Statistic title={metric.title} value={metric.value} prefix={metric.icon} />
            </Card>
          </Col>
        ))}
      </Row>
      <Row gutter={[16, 16]}>
        <Col xs={24} lg={9}>
          <Card title="Readiness" className="soft-card">
            <Space direction="vertical" size="middle" style={{ width: '100%' }}>
              <Badge status={errorCount ? 'error' : 'success'} text={errorCount ? `${errorCount} blocking issue(s)` : 'No blocking validation errors'} />
              <Badge status={warningCount ? 'warning' : 'success'} text={warningCount ? `${warningCount} warning(s)` : 'No warnings'} />
              <Text type="secondary">SQLite is the primary local database. PostgreSQL backup is optional and environment-driven.</Text>
            </Space>
          </Card>
        </Col>
        {!isGuest && (
          <Col xs={24} lg={15}>
            <Card title="Recent Inventory" className="soft-card table-card">
              <Table
                size="small"
                rowKey="name"
                pagination={false}
                dataSource={[...inventory.hosts, ...inventory.routers].slice(0, 8)}
                columns={[
                  { title: 'Name', dataIndex: 'name' },
                  { title: 'Host', dataIndex: 'host_name', render: (v, row) => v || row.hostname || '-' },
                  { title: 'Network', dataIndex: 'network', render: (v) => v || '-' },
                  { title: 'Tags', dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
                ]}
              />
            </Card>
          </Col>
        )}
      </Row>
    </>
  );
}

function InventoryView({ inventory }: { inventory: Inventory }) {
  return (
    <>
      <Title level={2}>Inventory</Title>
      <Tabs
        items={[
          { key: 'hosts', label: 'SSH Hosts', children: <GenericTable rows={inventory.hosts} /> },
          { key: 'routers', label: 'Routers', children: <GenericTable rows={inventory.routers} /> },
          { key: 'identities', label: 'Identities', children: <GenericTable rows={inventory.identities} /> },
          { key: 'vpn', label: 'VPN Profiles', children: <GenericTable rows={inventory.vpn_profiles} /> },
          { key: 'trust', label: 'Trust', children: <GenericTable rows={inventory.trust_relationships} /> },
          { key: 'networks', label: 'Networks', children: <GenericTable rows={inventory.networks} /> },
        ]}
      />
    </>
  );
}

function ConfigView({ config, diff }: { config: string; diff: string }) {
  return (
    <>
      <Title level={2}>SSH Config Preview</Title>
      <Tabs
        items={[
          { key: 'preview', label: 'Generated', children: <pre className="config-preview">{config || 'No config rendered.'}</pre> },
          { key: 'diff', label: 'Diff', children: <pre className="config-preview">{diff || 'No diff available.'}</pre> },
        ]}
      />
    </>
  );
}

function ValidationView({ issues }: { issues: ValidationIssue[] }) {
  return (
    <>
      <Title level={2}>Validation</Title>
      {issues.length === 0 ? (
        <Alert type="success" showIcon message="Inventory is valid." />
      ) : (
        <div className="issue-list">
          {issues.map((issue, index) => (
            <Alert key={`${issue.code}-${index}`} type={issue.severity === 'error' ? 'error' : 'warning'} showIcon message={`${issue.code}: ${issue.message}`} />
          ))}
        </div>
      )}
    </>
  );
}

function SettingsView({ settings, onRunBackup, email }: { settings: Settings | null; onRunBackup: () => void; email: string }) {
  const [running, setRunning] = useState(false);
  const runBackup = async () => {
    setRunning(true);
    try {
      await axios.post('/api/backup/run', null, { params: { email } });
      message.success('Backup completed.');
      onRunBackup();
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'Backup failed.');
    } finally {
      setRunning(false);
    }
  };

  return (
    <>
      <Title level={2}>Settings</Title>
      <Row gutter={[16, 16]}>
        <Col xs={24} lg={10}>
          <Card title="Runtime" className="soft-card">
            <Space direction="vertical" style={{ width: '100%' }}>
              <Text>SQLite: {settings?.database_url || '-'}</Text>
              <Text>Admin: {settings?.admin_email || '-'}</Text>
              <Text>SMTP relay: {settings?.smtp_configured ? 'configured' : 'not configured'}</Text>
              <Text>PostgreSQL backup: {settings?.postgres_backup_configured ? 'configured' : 'not configured'}</Text>
              <Text>Backup interval: {settings?.postgres_backup_interval_seconds || '-'} seconds</Text>
              <Button type="primary" disabled={!settings?.postgres_backup_configured} loading={running} onClick={runBackup}>
                Run Backup
              </Button>
            </Space>
          </Card>
        </Col>
        <Col xs={24} lg={14}>
          <Card title="Application Settings" className="soft-card table-card">
            <Table
              size="small"
              rowKey="key"
              dataSource={settings?.settings || []}
              columns={[
                { title: 'Key', dataIndex: 'key' },
                { title: 'Value', dataIndex: 'value' },
                { title: 'Updated', dataIndex: 'updated_at' },
              ]}
            />
          </Card>
        </Col>
        <Col span={24}>
          <Card title="Backup Runs" className="soft-card table-card">
            <Table
              size="small"
              rowKey="id"
              dataSource={settings?.backup_runs || []}
              columns={[
                { title: 'ID', dataIndex: 'id', width: 80 },
                { title: 'Status', dataIndex: 'status', render: (v) => <Tag color={v === 'success' ? 'green' : v === 'error' ? 'red' : 'blue'}>{v}</Tag> },
                { title: 'Message', dataIndex: 'message' },
                { title: 'Started', dataIndex: 'started_at' },
                { title: 'Finished', dataIndex: 'finished_at' },
              ]}
            />
          </Card>
        </Col>
      </Row>
    </>
  );
}

function GenericTable({ rows }: { rows: Array<Record<string, any>> }) {
  const columns = [
    { title: 'Name', dataIndex: 'name', render: (v: any, row: any) => v || row.host || row.identity || '-' },
    { title: 'Primary', render: (_: any, row: any) => row.host_name || row.hostname || row.endpoint || row.user || row.owner || '-' },
    { title: 'Network/Target', render: (_: any, row: any) => row.network || row.target || row.host || '-' },
    { title: 'Tags', dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
  ];
  return (
    <Card className="soft-card table-card">
      <Table size="small" rowKey={(row) => row.name || `${row.host}-${row.user}-${row.identity}`} dataSource={rows} columns={columns} />
    </Card>
  );
}

function TagList({ tags }: { tags?: string[] }) {
  if (!tags?.length) return <Text type="secondary">-</Text>;
  return (
    <>
      {tags.map((tag) => (
        <Tag key={tag}>{tag}</Tag>
      ))}
    </>
  );
}

export default App;
