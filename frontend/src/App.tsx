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
  Modal,
  Progress,
  Row,
  Select,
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
  InfoCircleOutlined,
  KeyOutlined,
  LockOutlined,
  LoginOutlined,
  LogoutOutlined,
  PartitionOutlined,
  ReloadOutlined,
  SafetyCertificateOutlined,
  SettingOutlined,
  RobotOutlined,
  SendOutlined,
  TeamOutlined,
} from '@ant-design/icons';
import axios from 'axios';
import { useTranslation } from 'react-i18next';
import { useAuth } from './AuthContext';

const { Header, Content, Footer } = Layout;
const { Title, Paragraph, Text } = Typography;
const PATH_TO_KEY: Record<string, string> = {
  '/': 'dashboard',
  '/dashboard': 'dashboard',
  '/inventory': 'inventory',
  '/config': 'config',
  '/validation': 'validation',
  '/settings': 'settings',
  '/about': 'about',
  '/login': 'dashboard',
};
const KEY_TO_PATH: Record<string, string> = {
  dashboard: '/dashboard',
  inventory: '/inventory',
  config: '/config',
  validation: '/validation',
  settings: '/settings',
  about: '/about',
};

type ValidationIssue = { severity: string; code: string; message: string };
type Inventory = {
  networks: Array<{ name: string; description?: string; tags?: string[] }>;
  routers: Array<Record<string, any>>;
  hosts: Array<Record<string, any>>;
  identities: Array<Record<string, any>>;
  vpn_profiles: Array<Record<string, any>>;
  trust_relationships: Array<Record<string, any>>;
};
type NetworkReport = {
  networks: Array<Record<string, any>>;
  routes: Array<Record<string, any>>;
  vpns: Array<Record<string, any>>;
  router_clients: Array<Record<string, any>>;
};
type Summary = {
  networks: number;
  routers: number;
  hosts: number;
  identities: number;
  vpn_profiles: number;
  trust_relationships: number;
  archived_hosts?: number;
  duplicate_hosts?: number;
  merge_suggestions?: number;
  users?: number;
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
type HostGroup = { key: string; label: string; host_ids: string[] };

const emptyInventory: Inventory = {
  networks: [],
  routers: [],
  hosts: [],
  identities: [],
  vpn_profiles: [],
  trust_relationships: [],
};

const App: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { user, loading: authLoading, requestMagicLink, verifyToken, logout, authParams } = useAuth();
  const [active, setActive] = useState(PATH_TO_KEY[window.location.pathname] || 'dashboard');
  const [inventory, setInventory] = useState<Inventory>(emptyInventory);
  const [networkReport, setNetworkReport] = useState<NetworkReport>({ networks: [], routes: [], vpns: [], router_clients: [] });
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
      const summaryRes = await axios.get('/api/summary', { params: authParams() });
      setSummary(summaryRes.data);

      if (!user) {
        setInventory(emptyInventory);
        setNetworkReport({ networks: [], routes: [], vpns: [], router_clients: [] });
        setConfig('');
        setDiff('');
        setSettings(null);
        return;
      }

      const [inventoryRes, networkRes, previewRes, diffRes] = await Promise.all([
        axios.get('/api/inventory', { params: authParams() }),
        axios.get('/api/networks', { params: authParams() }),
        axios.get('/api/config/preview', { params: authParams() }),
        axios.get('/api/config/diff', { params: authParams() }),
      ]);
      setInventory(inventoryRes.data);
      setNetworkReport(networkRes.data || { networks: [], routes: [], vpns: [], router_clients: [] });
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
    document.title = `${t(active)} | Netward Manager`;
  }, [active, t]);

  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const token = params.get('token');
    if (window.location.pathname === '/login' && token && !verificationStarted.current) {
      verificationStarted.current = true;
      verifyToken(token)
        .then(() => {
          window.history.replaceState({}, '', KEY_TO_PATH.dashboard);
          setActive('dashboard');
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
      { title: t('networks'), value: summary?.networks || 0, icon: <PartitionOutlined /> },
      { title: t('routers'), value: summary?.routers || 0, icon: <CloudServerOutlined /> },
      { title: t('ssh_hosts'), value: summary?.hosts || 0, icon: <ApiOutlined /> },
      { title: t('identities'), value: summary?.identities || 0, icon: <KeyOutlined /> },
      { title: t('vpn_profiles'), value: summary?.vpn_profiles || 0, icon: <BranchesOutlined /> },
      { title: t('trust_links'), value: summary?.trust_relationships || 0, icon: <SafetyCertificateOutlined /> },
      { title: t('users'), value: summary?.users || 0, icon: <TeamOutlined /> },
      { title: t('archived_hosts'), value: summary?.archived_hosts || 0, icon: <LockOutlined /> },
      { title: t('duplicate_hosts'), value: summary?.duplicate_hosts || 0, icon: <ApiOutlined /> },
      { title: t('merge_suggestions'), value: summary?.merge_suggestions || 0, icon: <BranchesOutlined /> },
    ],
    [summary, t],
  );

  const menuItems = [
    { key: 'dashboard', icon: <DashboardOutlined />, label: t('dashboard') },
    ...(user ? [
      { key: 'inventory', icon: <PartitionOutlined />, label: t('inventory') },
      { key: 'config', icon: <CodeOutlined />, label: t('ssh_config') },
      { key: 'validation', icon: <CheckCircleOutlined />, label: t('validation') },
    ] : []),
    ...(user ? [{ key: 'settings', icon: <SettingOutlined />, label: t('settings') }] : []),
    { key: 'about', icon: <InfoCircleOutlined />, label: t('about') },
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
            onClick={(item) => {
              setActive(item.key);
              window.history.pushState({}, '', KEY_TO_PATH[item.key] || '/dashboard');
            }}
            style={{ flex: 1, minWidth: 0, borderBottom: 0, background: 'transparent' }}
            items={menuItems}
          />
          {user ? (
            <Space>
              <Select
                size="small"
                value={i18n.language}
                onChange={(lng) => {
                  i18n.changeLanguage(lng);
                  localStorage.setItem('netward_lang', lng);
                }}
                options={[{ value: 'zh-TW', label: '繁中' }, { value: 'en', label: 'EN' }]}
              />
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
                {t('login')}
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
              message={t('data_not_ready')}
              description={error}
              action={<Button type="primary" onClick={initInventory}>{t('initialize')}</Button>}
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
          {active === 'inventory' && user && <InventoryView inventory={inventory} networkReport={networkReport} />}
          {active === 'config' && user && <ConfigView config={config} diff={diff} />}
          {active === 'validation' && user && <ValidationView issues={issues} />}
          {active === 'settings' && user && <SettingsView settings={settings} onRunBackup={load} email={user.email} isAdmin={user.role === 'admin'} />}
          {active === 'about' && <AboutView summary={summary} />}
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
  const { t } = useTranslation();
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
          message={t('guest_view')}
          description={t('guest_view_desc')}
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
          <Card title={t('readiness')} className="soft-card">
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
                  { title: t('name'), dataIndex: 'name' },
                  { title: t('host'), dataIndex: 'host_name', render: (v, row) => v || row.hostname || '-' },
                  { title: t('networks'), dataIndex: 'network', render: (v) => v || '-' },
                  { title: t('tags'), dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
                ]}
              />
            </Card>
          </Col>
        )}
      </Row>
    </>
  );
}

function AboutView({ summary }: { summary: Summary | null }) {
  const { t } = useTranslation();
  const { user, authParams } = useAuth();
  const [about, setAbout] = useState<any | null>(null);
  const [report, setReport] = useState({ category: 'bug', subject: '', details: '' });
  const [reporting, setReporting] = useState(false);

  useEffect(() => {
    axios.get('/api/about').then((res) => setAbout(res.data)).catch(() => {});
  }, []);

  const submitReport = async () => {
    if (!report.subject.trim() || !report.details.trim()) {
      message.warning(t('report_required'));
      return;
    }
    setReporting(true);
    try {
      await axios.post('/api/problem-reports', {
        ...report,
        email: user?.email,
      });
      message.success(t('report_submitted'));
      setReport({ category: 'bug', subject: '', details: '' });
    } catch (err: any) {
      message.error(err?.response?.data?.error || t('report_failed'));
    } finally {
      setReporting(false);
    }
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <div className="page-title">
        <Title level={2}>{t('about_netward')}</Title>
        <Paragraph type="secondary">{t('about_netward_desc')}</Paragraph>
      </div>
      <Row gutter={[16, 16]}>
        <Col xs={24} lg={14}>
          <Card className="soft-card" title={t('project_features')}>
            <Space direction="vertical" style={{ width: '100%' }}>
              {[
                t('feature_ssh_inventory'),
                t('feature_openwrt'),
                t('feature_network_topology'),
                t('feature_key_audit'),
                t('feature_config_safety'),
                t('feature_vpn'),
              ].map((item) => <Alert key={item} type="info" showIcon message={item} />)}
            </Space>
          </Card>
        </Col>
        <Col xs={24} lg={10}>
          <Card className="soft-card" title={t('system_info')}>
            <Space direction="vertical" style={{ width: '100%' }}>
              <Text><strong>{t('version')}:</strong> {about?.version || '-'}</Text>
              <Text><strong>{t('auth')}:</strong> {about?.auth || '-'}</Text>
              <Text><strong>{t('database')}:</strong> {about?.database || '-'}</Text>
              <Text><strong>{t('users')}:</strong> {summary?.users || 0}</Text>
              <Text><strong>{t('assistant')}:</strong> {about?.assistant_name || 'Netward Assistant'}</Text>
              <Text type="secondary">{about?.assistant_scope || t('assistant_scope')}</Text>
            </Space>
          </Card>
        </Col>
      </Row>
      <Row gutter={[16, 16]}>
        <Col xs={24} lg={13}>
          <AssistantCard />
        </Col>
        <Col xs={24} lg={11}>
          <Card className="soft-card" title={t('report_problem')}>
            <Space direction="vertical" style={{ width: '100%' }}>
              <Select
                value={report.category}
                onChange={(category) => setReport((prev) => ({ ...prev, category }))}
                options={[
                  { value: 'bug', label: t('report_bug') },
                  { value: 'data', label: t('report_data_issue') },
                  { value: 'feature', label: t('report_feature') },
                  { value: 'other', label: t('report_other') },
                ]}
              />
              <Input placeholder={t('report_subject')} value={report.subject} onChange={(event) => setReport((prev) => ({ ...prev, subject: event.target.value }))} />
              <Input.TextArea rows={6} placeholder={t('report_details')} value={report.details} onChange={(event) => setReport((prev) => ({ ...prev, details: event.target.value }))} />
              <Button type="primary" loading={reporting} onClick={submitReport}>{t('submit_report')}</Button>
            </Space>
          </Card>
        </Col>
      </Row>
    </Space>
  );
}

function AssistantCard() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const [messages, setMessages] = useState<Array<{ sender: 'user' | 'assistant'; text: string }>>([
    { sender: 'assistant', text: t('assistant_greeting') },
  ]);
  const [input, setInput] = useState('');
  const [loading, setLoading] = useState(false);

  const send = async () => {
    const text = input.trim();
    if (!text) return;
    setMessages((prev) => [...prev, { sender: 'user', text }]);
    setInput('');
    setLoading(true);
    try {
      const res = await axios.post('/api/assistant/chat', { email: user?.email, message: text });
      setMessages((prev) => [...prev, { sender: 'assistant', text: res.data.reply || t('assistant_fallback') }]);
    } catch {
      setMessages((prev) => [...prev, { sender: 'assistant', text: t('assistant_fallback') }]);
    } finally {
      setLoading(false);
    }
  };

  return (
    <Card className="soft-card" title={<Space><RobotOutlined />{t('assistant')}</Space>}>
      <Space direction="vertical" style={{ width: '100%' }}>
        <div className="assistant-thread">
          {messages.map((msg, index) => (
            <div key={index} className={`assistant-message ${msg.sender === 'user' ? 'from-user' : 'from-assistant'}`}>
              <Text>{msg.text}</Text>
            </div>
          ))}
        </div>
        <Space.Compact style={{ width: '100%' }}>
          <Input value={input} onChange={(event) => setInput(event.target.value)} onPressEnter={send} placeholder={t('assistant_placeholder')} />
          <Button type="primary" icon={<SendOutlined />} loading={loading} onClick={send}>{t('send')}</Button>
        </Space.Compact>
      </Space>
    </Card>
  );
}

function InventoryView({ inventory, networkReport }: { inventory: Inventory; networkReport: NetworkReport }) {
  const { t } = useTranslation();
  return (
    <>
      <Title level={2}>{t('inventory')}</Title>
      <Tabs
        items={[
          { key: 'hosts', label: t('ssh_hosts'), children: <SshHostsView rows={inventory.hosts} /> },
          { key: 'routers', label: t('routers'), children: <RoutersView rows={inventory.routers} /> },
          { key: 'networks', label: t('networks'), children: <NetworksView report={networkReport} /> },
          { key: 'identities', label: t('identities'), children: <IdentitiesView rows={inventory.identities} /> },
          { key: 'vpn', label: t('vpn_profiles'), children: <GenericTable rows={inventory.vpn_profiles} /> },
          { key: 'trust', label: t('trust_links'), children: <GenericTable rows={inventory.trust_relationships} /> },
        ]}
      />
    </>
  );
}

function ConfigView({ config, diff }: { config: string; diff: string }) {
  const { t } = useTranslation();
  const { authParams } = useAuth();
  const [backups, setBackups] = useState<any>({ backups: [], remote_configs: [], current: null });
  const [busy, setBusy] = useState(false);

  const loadBackups = async () => {
    const res = await axios.get('/api/config/backups', { params: authParams() });
    setBackups(res.data || { backups: [], remote_configs: [], current: null });
  };

  useEffect(() => {
    loadBackups().catch(() => {});
  }, []);

  const backupNow = async () => {
    setBusy(true);
    try {
      await axios.post('/api/config/backup-now', null, { params: authParams() });
      message.success(t('backup_created'));
      loadBackups();
    } catch (err: any) {
      message.error(err?.response?.data?.error || t('backup_failed'));
    } finally {
      setBusy(false);
    }
  };

  const applyGenerated = () => {
    Modal.confirm({
      title: t('replace_ssh_config'),
      content: t('replace_ssh_config_desc'),
      okText: t('replace'),
      cancelText: t('cancel'),
      onOk: async () => {
        setBusy(true);
        try {
          await axios.post('/api/config/apply', null, { params: authParams() });
          message.success(t('ssh_config_replaced'));
          await loadBackups();
        } catch (err: any) {
          message.error(err?.response?.data?.error || t('replace_failed'));
        } finally {
          setBusy(false);
        }
      },
    });
  };

  const restoreBackup = (path: string) => {
    Modal.confirm({
      title: t('restore_backup'),
      content: path,
      okText: t('restore'),
      cancelText: t('cancel'),
      onOk: async () => {
        setBusy(true);
        try {
          await axios.post('/api/config/restore', { path }, { params: authParams() });
          message.success(t('backup_restored'));
          await loadBackups();
        } catch (err: any) {
          message.error(err?.response?.data?.error || t('restore_failed'));
        } finally {
          setBusy(false);
        }
      },
    });
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Title level={2}>{t('ssh_config')}</Title>
      <Card className="soft-card">
        <Space wrap>
          <Button loading={busy} onClick={backupNow}>{t('backup_now')}</Button>
          <Button type="primary" loading={busy} onClick={applyGenerated}>{t('replace_ssh_config')}</Button>
        </Space>
      </Card>
      <Tabs
        items={[
          { key: 'preview', label: t('generated'), children: <pre className="config-preview">{config || 'No config rendered.'}</pre> },
          { key: 'diff', label: t('diff'), children: <pre className="config-preview">{diff || 'No diff available.'}</pre> },
          {
            key: 'backups',
            label: t('ssh_config_backups'),
            children: (
              <Card className="soft-card table-card">
                <Table
                  size="small"
                  rowKey="path"
                  dataSource={backups.backups || []}
                  columns={[
                    { title: t('path'), dataIndex: 'path', ellipsis: true },
                    { title: t('hosts'), dataIndex: 'host_count' },
                    { title: t('issues'), dataIndex: 'issues', render: (issues?: any[]) => issues?.length || 0 },
                    { title: t('suggested_action'), render: (_: unknown, row: any) => row.issues?.length ? t('review_before_restore') : t('safe_to_restore') },
                    { title: '', render: (_: unknown, row: any) => <Button size="small" onClick={() => restoreBackup(row.path)}>{t('restore')}</Button> },
                  ]}
                  expandable={{
                    expandedRowRender: (row) => <IssueList issues={row.issues || []} />,
                  }}
                />
              </Card>
            ),
          },
          {
            key: 'remote',
            label: t('remote_ssh_configs'),
            children: (
              <Card className="soft-card table-card">
                <Table
                  size="small"
                  rowKey="id"
                  dataSource={backups.remote_configs || []}
                  columns={[
                    { title: t('source'), dataIndex: 'source_label' },
                    { title: t('host'), dataIndex: 'source_host', render: (v) => v || '-' },
                    { title: t('path'), dataIndex: 'path' },
                    { title: t('hosts'), dataIndex: 'host_count' },
                    { title: t('issues'), dataIndex: 'issues', render: (issues?: any[]) => issues?.length || 0 },
                    { title: t('suggested_action'), render: (_: unknown, row: any) => row.issues?.length ? t('review_imported_config') : t('no_action_needed') },
                  ]}
                  expandable={{
                    expandedRowRender: (row) => <IssueList issues={row.issues || []} />,
                  }}
                />
              </Card>
            ),
          },
        ]}
      />
    </Space>
  );
}

function IssueList({ issues }: { issues: any[] }) {
  const { t } = useTranslation();
  if (!issues.length) return <Text type="secondary">{t('no_issues')}</Text>;
  return (
    <Space direction="vertical" style={{ width: '100%' }}>
      {issues.map((issue, index) => (
        <Alert
          key={`${issue.code}-${index}`}
          type={issue.severity === 'error' ? 'error' : 'warning'}
          showIcon
          message={`${issue.code}: ${issue.message}`}
          description={issueSuggestion(issue.code, t)}
        />
      ))}
    </Space>
  );
}

function NetworksView({ report }: { report: NetworkReport }) {
  const { t } = useTranslation();
  const [familyFilter, setFamilyFilter] = useState('all');
  const networks = (report.networks || []).filter((network) => familyFilter === 'all' || network.ip_family === familyFilter);
  const defaultRoutes = (report.routes || []).filter((route) => route.destination === 'default');

  return (
    <Tabs
      items={[
        {
          key: 'topology',
          label: t('network_topology'),
          children: (
            <Space direction="vertical" size="middle" style={{ width: '100%' }}>
              <Card className="soft-card">
                <Space wrap>
                  <Select
                    value={familyFilter}
                    onChange={setFamilyFilter}
                    options={[
                      { value: 'all', label: t('all_networks') },
                      { value: 'ipv4', label: 'IPv4' },
                      { value: 'ipv6', label: 'IPv6' },
                    ]}
                    style={{ width: 160 }}
                  />
                  <Text type="secondary">{t('network_identity_hint')}</Text>
                </Space>
              </Card>
              <Card title={t('network_topology')} className="soft-card">
                <div className="topology-list">
                  {networks.map((network) => (
                    <div className="topology-row" key={network.key}>
                      <div className="topology-network">
                        <Text strong>{network.network_cidr}</Text>
                        <Space wrap size={4}>
                          <Tag color={network.ip_family === 'ipv6' ? 'geekblue' : 'blue'}>{network.ip_family?.toUpperCase()}</Tag>
                          {(network.interface_kinds || []).map((kind: string) => <Tag key={kind} color={networkKindColor(kind)}>{displayNetworkKind(kind, t)}</Tag>)}
                          {(network.address_sources || []).map((source: string) => <Tag key={source} color={source === 'dynamic' ? 'green' : 'gold'}>{displayAddressSource(source, t)}</Tag>)}
                        </Space>
                      </div>
                      <div className="topology-link" />
                      <div className="topology-gateway">
                        <Text>{t('default_gateway')}</Text>
                        <Text strong>{network.gateway_ip || '-'}</Text>
                        <Text type="secondary">{network.gateway_mac || t('gateway_mac_unknown')}</Text>
                      </div>
                      <div className="topology-link" />
                      <div className="topology-hosts">
                        {(network.hosts || []).slice(0, 8).map((host: any) => (
                          <Tag key={`${host.host_id}-${host.interface_name}-${host.ip_cidr}`} color={networkKindColor(host.interface_kind)}>
                            {host.host_alias} · {host.interface_name} · {host.ip_cidr || '-'}
                          </Tag>
                        ))}
                        {(network.hosts || []).length > 8 && <Tag>{`+${network.hosts.length - 8}`}</Tag>}
                      </div>
                    </div>
                  ))}
                  {!networks.length && <Text type="secondary">{t('no_network_probe_data')}</Text>}
                </div>
              </Card>
              <Card title={t('known_networks')} className="soft-card table-card">
                <Table
                  size="small"
                  rowKey="key"
                  dataSource={networks}
                  columns={[
                    { title: t('subnet'), dataIndex: 'network_cidr' },
                    { title: t('type'), dataIndex: 'ip_family', render: (v) => String(v || '-').toUpperCase() },
                    { title: t('default_gateway'), dataIndex: 'gateway_ip', render: (v) => v || '-' },
                    { title: t('gateway_mac'), dataIndex: 'gateway_mac', render: (v) => v || '-' },
                    { title: t('hosts'), dataIndex: 'host_count' },
                    { title: t('interfaces'), dataIndex: 'interface_count' },
                    { title: t('addressing'), dataIndex: 'address_sources', render: (items?: string[]) => <TagList tags={(items || []).map((v) => `addr:${v}`)} /> },
                    { title: t('interfaces'), dataIndex: 'interface_kinds', render: (items?: string[]) => <TagList tags={(items || []).map((v) => `if:${v}`)} /> },
                  ]}
                />
              </Card>
              <Card title={t('default_routes')} className="soft-card table-card">
                <Table
                  size="small"
                  rowKey={(row) => `${row.host_alias}-${row.ip_family}-${row.interface_name}-${row.gateway_ip}`}
                  dataSource={defaultRoutes}
                  columns={[
                    { title: t('host'), dataIndex: 'host_alias' },
                    { title: t('type'), dataIndex: 'ip_family', render: (v) => String(v || '-').toUpperCase() },
                    { title: t('interface'), dataIndex: 'interface_name', render: (v) => v || '-' },
                    { title: t('default_gateway'), dataIndex: 'gateway_ip', render: (v) => v || '-' },
                    { title: t('gateway_mac'), dataIndex: 'gateway_mac', render: (v) => v || '-' },
                    { title: t('link_type'), dataIndex: 'route_kind', render: (v) => v ? displayNetworkKind(v, t) : '-' },
                  ]}
                />
              </Card>
            </Space>
          ),
        },
        {
          key: 'vpn',
          label: t('vpn_status'),
          children: <NetworkVpnView rows={report.vpns || []} />,
        },
        {
          key: 'clients',
          label: t('router_clients'),
          children: <RouterClientsView rows={report.router_clients || []} />,
        },
      ]}
    />
  );
}

function RouterClientsView({ rows }: { rows: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card title={t('router_clients')} className="soft-card table-card">
        <Table
          size="small"
          rowKey={(row) => `${row.router_alias}-${row.source}-${row.ip_address}-${row.mac_address}`}
          dataSource={rows}
          columns={[
            { title: t('router'), dataIndex: 'router_alias' },
            { title: t('source'), dataIndex: 'source', render: (v) => <Tag color={clientSourceColor(v)}>{displayClientSource(v, t)}</Tag> },
            { title: 'IP', dataIndex: 'ip_address', render: (v) => v || '-' },
            { title: 'MAC', dataIndex: 'mac_address', render: (v) => v || '-' },
            { title: t('hostname'), dataIndex: 'hostname', render: (v) => v || '-' },
            { title: t('interface'), dataIndex: 'interface_name', render: (v) => v || '-' },
            { title: t('expires_at'), dataIndex: 'expires_at', render: (v) => v || '-' },
            { title: t('raw'), dataIndex: 'raw_line', ellipsis: true },
          ]}
        />
      </Card>
      {!rows.length && <Alert type="info" showIcon message={t('no_router_clients')} />}
    </Space>
  );
}

function NetworkVpnView({ rows }: { rows: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card title={t('openvpn_connections')} className="soft-card table-card">
        <Table
          size="small"
          rowKey={(row) => `${row.host_alias}-${row.config_path}`}
          dataSource={rows}
          expandable={{
            expandedRowRender: (row) => <pre className="config-preview compact-preview">{row.raw_config || '-'}</pre>,
          }}
          columns={[
            { title: t('host'), dataIndex: 'host_alias' },
            { title: t('mode'), dataIndex: 'mode', render: (v) => <Tag color={v === 'server' ? 'blue' : 'green'}>{v || '-'}</Tag> },
            { title: t('status'), dataIndex: 'status', render: (v) => <Tag color={v === 'running' ? 'green' : v === 'detected' ? 'blue' : 'default'}>{v || '-'}</Tag> },
            { title: t('enabled'), dataIndex: 'enabled', render: (v) => v || '-' },
            { title: t('config_path'), dataIndex: 'config_path', ellipsis: true },
            { title: t('proto'), dataIndex: 'proto', render: (v) => v || '-' },
            { title: t('interface'), dataIndex: 'dev', render: (v) => v || '-' },
            { title: t('remote'), dataIndex: 'remote', render: (v) => v || '-' },
            { title: t('port'), dataIndex: 'local_port', render: (v) => v || '-' },
            { title: t('tunnel_network'), dataIndex: 'tunnel_network', render: (v) => v || '-' },
            { title: t('routes'), dataIndex: 'routes', render: (items?: string[]) => (items || []).length ? (items || []).join(', ') : '-' },
          ]}
        />
      </Card>
      {!rows.length && <Alert type="info" showIcon message={t('no_openvpn_data')} />}
    </Space>
  );
}

function SshHostsView({ rows }: { rows: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  const { user, authParams } = useAuth();
  const [selected, setSelected] = useState<React.Key[]>([]);
  const [groups, setGroups] = useState<HostGroup[]>([]);
  const [tagFilter, setTagFilter] = useState<string[]>([]);
  const [subnetFilter, setSubnetFilter] = useState<string[]>([]);
  const [archiveFilter, setArchiveFilter] = useState('active');
  const [keyword, setKeyword] = useState('');
  const [mergeOpen, setMergeOpen] = useState(false);
  const [createOpen, setCreateOpen] = useState(false);
  const [mergeValues, setMergeValues] = useState<Record<string, any>>({});
  const [newHost, setNewHost] = useState<Record<string, any>>({ ssh_port: 22, source_label: 'manual' });
  const [busy, setBusy] = useState(false);
  const [probeJob, setProbeJob] = useState<any | null>(null);
  const [importJob, setImportJob] = useState<any | null>(null);

  const loadGroups = async () => {
    if (!user) return;
    const res = await axios.get('/api/ssh-hosts/groups', { params: authParams() });
    setGroups(res.data.groups || []);
  };

  useEffect(() => {
    loadGroups().catch(() => setGroups([]));
  }, [user?.email, rows.length]);

  const allTags = tagOptions(rows, t);
  const allSubnets = subnetOptions(rows);
  const selectedRows = rows.filter((row) => selected.includes(row.name));

  const filtered = rows.filter((row) => {
    const text = JSON.stringify(row).toLowerCase();
    const rowTags = (row.tags || []) as string[];
    const archived = rowTags.includes('archived');
    const rowSubnets = subnetKeys(row.host_name || primaryAlias(row));
    return (
      (archiveFilter === 'all' || (archiveFilter === 'archived' ? archived : !archived)) &&
      (!keyword || text.includes(keyword.toLowerCase())) &&
      (!tagFilter.length || tagFilter.every((tag) => rowTags.includes(tag))) &&
      (!subnetFilter.length || subnetFilter.some((subnet) => rowSubnets.includes(subnet)))
    );
  });

  const startMerge = () => {
    if (selectedRows.length < 2) {
      message.warning('Select at least two hosts to merge.');
      return;
    }
    const first = selectedRows[0];
    setMergeValues({
      alias: primaryAlias(first),
      host_name: first.host_name || '',
      ssh_user: first.users?.[0]?.user || '',
      ssh_port: first.port || 22,
      identity_file: first.identity || '',
      proxy_jump: first.proxy_jump || '',
    });
    setMergeOpen(true);
  };

  const merge = async () => {
    setBusy(true);
    try {
      await axios.post('/api/ssh-hosts/merge', {
        ids: selected,
        merged: {
          alias: mergeValues.alias,
          host_name: emptyToNull(mergeValues.host_name),
          ssh_user: emptyToNull(mergeValues.ssh_user),
          ssh_port: Number(mergeValues.ssh_port || 22),
          identity_file: emptyToNull(mergeValues.identity_file),
          proxy_jump: emptyToNull(mergeValues.proxy_jump),
        },
      }, { params: authParams() });
      message.success('Hosts merged.');
      setMergeOpen(false);
      window.location.reload();
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'Merge failed.');
    } finally {
      setBusy(false);
    }
  };

  const probe = async () => {
    setBusy(true);
    try {
      const res = await axios.post('/api/ssh-hosts/probe', { ids: selected.length ? selected : undefined }, { params: authParams() });
      pollProbe(res.data.job_id);
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'Probe failed.');
      setBusy(false);
    }
  };

  const pollProbe = (jobId: string) => {
    const timer = window.setInterval(async () => {
      try {
        const res = await axios.get('/api/ssh-hosts/probe-status', { params: { ...authParams(), job_id: jobId } });
        setProbeJob(res.data);
        if (res.data.status === 'finished') {
          window.clearInterval(timer);
          setBusy(false);
          message.success(`Probe complete: ${res.data.success} success, ${res.data.failed} failed.`);
          window.location.reload();
        }
      } catch {
        window.clearInterval(timer);
        setBusy(false);
      }
    }, 700);
  };

  const createHost = async () => {
    setBusy(true);
    try {
      await axios.post('/api/ssh-hosts', {
        alias: newHost.alias,
        host_name: newHost.host_name,
        ssh_user: emptyToNull(newHost.ssh_user),
        ssh_port: Number(newHost.ssh_port || 22),
        identity_file: emptyToNull(newHost.identity_file),
        proxy_jump: emptyToNull(newHost.proxy_jump),
        source_label: newHost.source_label || 'manual',
      }, { params: authParams() });
      message.success('Host added.');
      setCreateOpen(false);
      window.location.reload();
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'Create host failed.');
    } finally {
      setBusy(false);
    }
  };

  const importReachable = async () => {
    setBusy(true);
    try {
      const res = await axios.post('/api/ssh-hosts/import-reachable', { ids: selected.length ? selected : undefined }, { params: authParams() });
      pollImport(res.data.job_id);
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'Nested import failed.');
      setBusy(false);
    }
  };

  const archiveSelected = async (archived: boolean) => {
    if (!selected.length) {
      message.warning(t('select_hosts_first'));
      return;
    }
    setBusy(true);
    try {
      await axios.post('/api/ssh-hosts/archive', { ids: selected, archived }, { params: authParams() });
      message.success(archived ? t('hosts_archived') : t('hosts_unarchived'));
      window.location.reload();
    } catch (err: any) {
      message.error(err?.response?.data?.error || t('archive_failed'));
    } finally {
      setBusy(false);
    }
  };

  const pollImport = (jobId: string) => {
    const timer = window.setInterval(async () => {
      try {
        const res = await axios.get('/api/ssh-hosts/import-reachable-status', { params: { ...authParams(), job_id: jobId } });
        setImportJob(res.data);
        if (res.data.status === 'finished') {
          window.clearInterval(timer);
          setBusy(false);
          message.success(`Import complete: ${res.data.imported} host entries.`);
          window.location.reload();
        }
      } catch {
        window.clearInterval(timer);
        setBusy(false);
      }
    }, 700);
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card className="soft-card">
        <Space wrap>
          <Input.Search placeholder={t('filter_hosts')} allowClear value={keyword} onChange={(event) => setKeyword(event.target.value)} style={{ width: 220 }} />
          <Select
            value={archiveFilter}
            onChange={setArchiveFilter}
            options={[
              { value: 'active', label: t('active_hosts') },
              { value: 'archived', label: t('archived_only') },
              { value: 'all', label: t('all_hosts') },
            ]}
            style={{ width: 160 }}
          />
          <Select mode="multiple" placeholder={t('tags')} value={tagFilter} onChange={setTagFilter} options={allTags} style={{ minWidth: 240 }} />
          <Select mode="multiple" placeholder={t('subnets')} value={subnetFilter} onChange={setSubnetFilter} options={allSubnets} style={{ minWidth: 260 }} />
          <Button onClick={() => setCreateOpen(true)}>{t('add_host')}</Button>
          <Button onClick={startMerge} disabled={selected.length < 2}>{t('merge')}</Button>
          <Button loading={busy} disabled={!selected.length} onClick={() => archiveSelected(true)}>{t('archive')}</Button>
          <Button loading={busy} disabled={!selected.length} onClick={() => archiveSelected(false)}>{t('unarchive')}</Button>
          <Button loading={busy} onClick={probe}>{t('probe_login')}</Button>
          <Button loading={busy} onClick={importReachable}>{t('import_from_reachable')}</Button>
        </Space>
      </Card>
      {!!groups.length && (
        <Card title={t('grouping_suggestions')} className="soft-card">
          <Space wrap>
            {groups.slice(0, 20).map((group) => (
              <Button key={group.key} size="small" onClick={() => setSelected(group.host_ids)}>
                {group.label} ({group.host_ids.length})
              </Button>
            ))}
          </Space>
        </Card>
      )}
      {probeJob && (
        <Card className="soft-card">
          <Progress
            percent={probeJob.total ? Math.round((probeJob.completed / probeJob.total) * 100) : 0}
            status={probeJob.status === 'finished' ? 'success' : 'active'}
          />
          <Text type="secondary">
            Total {probeJob.total}, probed {probeJob.completed}, success {probeJob.success}, failed {probeJob.failed}
          </Text>
        </Card>
      )}
      {importJob && (
        <Card className="soft-card">
          <Progress
            percent={importJob.total ? Math.round((importJob.completed / importJob.total) * 100) : 0}
            status={importJob.status === 'finished' ? 'success' : 'active'}
          />
          <Text type="secondary">
            Total {importJob.total}, checked {importJob.completed}, imported {importJob.imported}, failed {importJob.failed}
          </Text>
        </Card>
      )}
      <Card className="soft-card table-card">
        <Table
          size="small"
          rowKey="name"
          rowSelection={{ selectedRowKeys: selected, onChange: setSelected }}
          dataSource={filtered}
          columns={[
            { title: t('alias'), render: (_: unknown, row: any) => primaryAlias(row) },
            { title: t('host'), dataIndex: 'host_name', render: (v, row) => v || primaryAlias(row) },
            { title: t('subnet'), render: (_: unknown, row: any) => subnetKeys(row.host_name || primaryAlias(row))[0] },
            { title: t('user'), render: (_: unknown, row: any) => row.users?.[0]?.user || '-' },
            { title: t('port'), dataIndex: 'port', render: (v) => v || 22 },
            { title: t('tags'), dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
            { title: t('notes'), dataIndex: 'notes', ellipsis: true },
          ]}
        />
      </Card>
      <Modal title="Merge SSH Hosts" open={mergeOpen} onCancel={() => setMergeOpen(false)} onOk={merge} confirmLoading={busy}>
        <Space direction="vertical" style={{ width: '100%' }}>
          {['alias', 'host_name', 'ssh_user', 'ssh_port', 'identity_file', 'proxy_jump'].map((field) => (
            <Input
              key={field}
              addonBefore={field}
              value={mergeValues[field]}
              onChange={(event) => setMergeValues((prev) => ({ ...prev, [field]: event.target.value }))}
            />
          ))}
          <Text type="secondary">Conflicting values can be replaced here before the selected rows are merged.</Text>
        </Space>
      </Modal>
      <Modal title="Add SSH Host" open={createOpen} onCancel={() => setCreateOpen(false)} onOk={createHost} confirmLoading={busy}>
        <Space direction="vertical" style={{ width: '100%' }}>
          {['alias', 'host_name', 'ssh_user', 'ssh_port', 'identity_file', 'proxy_jump', 'source_label'].map((field) => (
            <Input
              key={field}
              addonBefore={field}
              value={newHost[field]}
              onChange={(event) => setNewHost((prev) => ({ ...prev, [field]: event.target.value }))}
            />
          ))}
        </Space>
      </Modal>
    </Space>
  );
}

function RoutersView({ rows }: { rows: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  const [tagFilter, setTagFilter] = useState<string[]>([]);
  const [subnetFilter, setSubnetFilter] = useState<string[]>([]);
  const [archiveFilter, setArchiveFilter] = useState('active');
  const [keyword, setKeyword] = useState('');
  const allTags = tagOptions(rows, t);
  const allSubnets = subnetOptions(rows);
  const filtered = rows.filter((row) => {
    const text = JSON.stringify(row).toLowerCase();
    const rowTags = (row.tags || []) as string[];
    const archived = rowTags.includes('archived');
    const rowSubnets = subnetKeys(routerHost(row));
    return (
      (archiveFilter === 'all' || (archiveFilter === 'archived' ? archived : !archived)) &&
      (!keyword || text.includes(keyword.toLowerCase())) &&
      (!tagFilter.length || tagFilter.every((tag) => rowTags.includes(tag))) &&
      (!subnetFilter.length || subnetFilter.some((subnet) => rowSubnets.includes(subnet)))
    );
  });

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card className="soft-card">
        <Space wrap>
          <Input.Search placeholder={t('filter_hosts')} allowClear value={keyword} onChange={(event) => setKeyword(event.target.value)} style={{ width: 220 }} />
          <Select
            value={archiveFilter}
            onChange={setArchiveFilter}
            options={[
              { value: 'active', label: t('active_hosts') },
              { value: 'archived', label: t('archived_only') },
              { value: 'all', label: t('all_hosts') },
            ]}
            style={{ width: 160 }}
          />
          <Select mode="multiple" placeholder={t('tags')} value={tagFilter} onChange={setTagFilter} options={allTags} style={{ minWidth: 240 }} />
          <Select mode="multiple" placeholder={t('subnets')} value={subnetFilter} onChange={setSubnetFilter} options={allSubnets} style={{ minWidth: 260 }} />
        </Space>
      </Card>
      <Card className="soft-card table-card">
        <Table
          size="small"
          rowKey="name"
          dataSource={filtered}
          columns={[
            { title: t('name'), dataIndex: 'name' },
            { title: t('host'), render: (_: unknown, row: any) => routerHost(row) },
            { title: t('subnet'), render: (_: unknown, row: any) => subnetKeys(routerHost(row))[0] },
            { title: t('networks'), dataIndex: 'network', render: (v) => v || '-' },
            { title: t('openwrt_version'), dataIndex: 'openwrt_version', render: (v) => v || '-' },
            { title: t('model'), dataIndex: 'model', render: (v) => v || '-' },
            { title: t('tags'), dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
            { title: t('notes'), dataIndex: 'notes', ellipsis: true },
          ]}
        />
      </Card>
    </Space>
  );
}

function IdentitiesView({ rows }: { rows: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  const { authParams } = useAuth();
  const [selected, setSelected] = useState<React.Key[]>([]);
  const [archiveFilter, setArchiveFilter] = useState('active');
  const [keyword, setKeyword] = useState('');
  const [busy, setBusy] = useState(false);

  const filtered = rows.filter((row) => {
    const tags = (row.tags || []) as string[];
    const archived = tags.includes('archived');
    const text = JSON.stringify(row).toLowerCase();
    return (
      (archiveFilter === 'all' || (archiveFilter === 'archived' ? archived : !archived)) &&
      (!keyword || text.includes(keyword.toLowerCase()))
    );
  });

  const archiveSelected = async (archived: boolean) => {
    const selectedRows = rows.filter((row) => selected.includes(row.key_id || row.name));
    if (!selectedRows.length) {
      message.warning(t('select_keys_first'));
      return;
    }
    setBusy(true);
    try {
      await axios.post('/api/ssh-keys/archive', {
        archived,
        keys: selectedRows.map((row) => ({ id: row.key_id, source_type: row.source_type || 'imported' })),
      }, { params: authParams() });
      message.success(archived ? t('keys_archived') : t('keys_unarchived'));
      window.location.reload();
    } catch (err: any) {
      message.error(err?.response?.data?.error || t('archive_failed'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card className="soft-card">
        <Space wrap>
          <Input.Search placeholder={t('filter_keys')} allowClear value={keyword} onChange={(event) => setKeyword(event.target.value)} style={{ width: 220 }} />
          <Select
            value={archiveFilter}
            onChange={setArchiveFilter}
            options={[
              { value: 'active', label: t('active_keys') },
              { value: 'archived', label: t('archived_only') },
              { value: 'all', label: t('all_keys') },
            ]}
            style={{ width: 160 }}
          />
          <Button loading={busy} disabled={!selected.length} onClick={() => archiveSelected(true)}>{t('archive')}</Button>
          <Button loading={busy} disabled={!selected.length} onClick={() => archiveSelected(false)}>{t('unarchive')}</Button>
        </Space>
      </Card>
      <Card className="soft-card table-card">
        <Table
          size="small"
          rowKey={(row) => row.key_id || row.name}
          rowSelection={{ selectedRowKeys: selected, onChange: setSelected }}
          dataSource={filtered}
          columns={[
            { title: t('name'), dataIndex: 'name' },
            { title: t('type'), dataIndex: 'key_type', render: (v) => v || '-' },
            { title: t('fingerprint'), dataIndex: 'fingerprint', ellipsis: true },
            { title: t('used_by_hosts'), dataIndex: 'host_usage_count' },
            { title: t('trusted_by_hosts'), dataIndex: 'trusted_host_count' },
            { title: t('stored_on'), render: (_: unknown, row: any) => `${row.source_host || '-'}${row.source_user ? ` / ${row.source_user}` : ''}${row.source_port ? `:${row.source_port}` : ''}` },
            { title: t('private_path'), dataIndex: 'identity_file', ellipsis: true, render: (v) => v || '-' },
            { title: t('tags'), dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
          ]}
        />
      </Card>
    </Space>
  );
}

function ValidationView({ issues }: { issues: ValidationIssue[] }) {
  const { t } = useTranslation();
  const { authParams } = useAuth();
  const [actions, setActions] = useState<Record<string, string>>({});

  const runIssueAction = async (issue: ValidationIssue, index: number) => {
    const selected = actions[`${issue.code}-${index}`] || issueActionOptions(issue.code, t)[0]?.value;
    if (selected === 'backup_config') {
      await axios.post('/api/config/backup-now', null, { params: authParams() });
      message.success(t('backup_created'));
    } else if (selected === 'open_settings') {
      window.history.pushState({}, '', '/settings');
      window.location.reload();
    } else if (selected === 'open_inventory') {
      window.history.pushState({}, '', '/inventory');
      window.location.reload();
    } else if (selected === 'open_config') {
      window.history.pushState({}, '', '/config');
      window.location.reload();
    } else {
      message.info(t('issue_action_recorded'));
    }
  };

  return (
    <>
      <Title level={2}>{t('validation')}</Title>
      {issues.length === 0 ? (
        <Alert type="success" showIcon message={t('inventory_valid')} />
      ) : (
        <div className="issue-list">
          {issues.map((issue, index) => (
            <Alert
              key={`${issue.code}-${index}`}
              type={issue.severity === 'error' ? 'error' : 'warning'}
              showIcon
              message={`${issue.code}: ${issue.message}`}
              description={
                <Space direction="vertical" style={{ width: '100%' }}>
                  <Text>{issueSuggestion(issue.code, t)}</Text>
                  <Space wrap>
                    <Select
                      value={actions[`${issue.code}-${index}`] || issueActionOptions(issue.code, t)[0]?.value}
                      onChange={(value) => setActions((prev) => ({ ...prev, [`${issue.code}-${index}`]: value }))}
                      options={issueActionOptions(issue.code, t)}
                      style={{ minWidth: 260 }}
                    />
                    <Button size="small" onClick={() => runIssueAction(issue, index)}>{t('run_action')}</Button>
                  </Space>
                </Space>
              }
            />
          ))}
        </div>
      )}
    </>
  );
}

function SettingsView({ settings, onRunBackup, email, isAdmin }: { settings: Settings | null; onRunBackup: () => void; email: string; isAdmin: boolean }) {
  const { t } = useTranslation();
  const [running, setRunning] = useState(false);
  const [importing, setImporting] = useState(false);
  const [editing, setEditing] = useState<Record<string, string>>({});
  const [keys, setKeys] = useState<any[]>([]);
  const [authz, setAuthz] = useState<any[]>([]);
  const [keyForm, setKeyForm] = useState<Record<string, string>>({ name: '', private_key_path: '', public_key: '' });

  const loadUserSecurity = async () => {
    const [keysRes, authzRes] = await Promise.all([
      axios.get('/api/ssh-keys', { params: { email } }),
      axios.get('/api/authorized-keys', { params: { email } }),
    ]);
    setKeys(keysRes.data.keys || []);
    setAuthz(authzRes.data.authorized_keys || []);
  };

  useEffect(() => {
    loadUserSecurity().catch(() => {});
  }, [email]);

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
  const runImport = async () => {
    setImporting(true);
    try {
      const res = await axios.post('/api/ssh/import', null, { params: { email } });
      message.success(`Imported ${res.data.hosts_imported} host entries and ${res.data.keys_imported} keys.`);
      onRunBackup();
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'SSH import failed.');
    } finally {
      setImporting(false);
    }
  };
  const saveSetting = async (key: string, value: string) => {
    await axios.put('/api/settings', { key, value }, { params: { email } });
    message.success('Setting updated.');
    onRunBackup();
  };
  const saveKey = async () => {
    await axios.post('/api/ssh-keys', {
      name: keyForm.name,
      private_key_path: emptyToNull(keyForm.private_key_path),
      public_key: keyForm.public_key,
    }, { params: { email } });
    message.success('SSH key saved.');
    setKeyForm({ name: '', private_key_path: '', public_key: '' });
    loadUserSecurity();
  };
  const generateKey = async () => {
    await axios.post('/api/ssh-keys/generate', { name: keyForm.name || 'netward_ed25519', key_type: 'ed25519' }, { params: { email } });
    message.success('SSH key generated.');
    loadUserSecurity();
  };

  return (
    <>
      <Title level={2}>{t('settings')}</Title>
      <Row gutter={[16, 16]}>
        {isAdmin && <Col xs={24} lg={10}>
          <Card title={t('runtime')} className="soft-card">
            <Space direction="vertical" style={{ width: '100%' }}>
              <Text>SQLite: {settings?.database_url || '-'}</Text>
              <Text>Admin: {settings?.admin_email || '-'}</Text>
              <Text>SMTP relay: {settings?.smtp_configured ? 'configured' : 'not configured'}</Text>
              <Text>PostgreSQL backup: {settings?.postgres_backup_configured ? 'configured' : 'not configured'}</Text>
              <Text>Backup interval: {settings?.postgres_backup_interval_seconds || '-'} seconds</Text>
              <Button type="primary" disabled={!settings?.postgres_backup_configured} loading={running} onClick={runBackup}>
                Run Backup
              </Button>
              <Button loading={importing} onClick={runImport}>
                Import Initial SSH
              </Button>
            </Space>
          </Card>
        </Col>}
        {isAdmin && <Col xs={24} lg={14}>
          <Card title={t('app_settings')} className="soft-card table-card">
            <Table
              size="small"
              rowKey="key"
              dataSource={settings?.settings || []}
              columns={[
                { title: t('key'), dataIndex: 'key' },
                {
                  title: t('value'),
                  dataIndex: 'value',
                  render: (value: string, row: { key: string }) => (
                    <Input
                      value={editing[row.key] ?? value}
                      onChange={(event) => setEditing((prev) => ({ ...prev, [row.key]: event.target.value }))}
                    />
                  ),
                },
                { title: t('updated'), dataIndex: 'updated_at' },
                {
                  title: '',
                  width: 90,
                  render: (_: unknown, row: { key: string; value?: string }) => (
                    <Button size="small" onClick={() => saveSetting(row.key, editing[row.key] ?? row.value ?? '')}>
                      {t('save')}
                    </Button>
                  ),
                },
              ]}
            />
          </Card>
        </Col>}
        <Col span={24}>
          <Card title={t('my_ssh_keys')} className="soft-card">
            <Space direction="vertical" style={{ width: '100%' }}>
              <Space.Compact style={{ width: '100%' }}>
                <Input placeholder="name" value={keyForm.name} onChange={(e) => setKeyForm((p) => ({ ...p, name: e.target.value }))} />
                <Input placeholder="private key path" value={keyForm.private_key_path} onChange={(e) => setKeyForm((p) => ({ ...p, private_key_path: e.target.value }))} />
                <Button onClick={generateKey}>{t('generate')}</Button>
              </Space.Compact>
              <Input.TextArea rows={3} placeholder="public key" value={keyForm.public_key} onChange={(e) => setKeyForm((p) => ({ ...p, public_key: e.target.value }))} />
              <Button type="primary" onClick={saveKey}>{t('save_public_key')}</Button>
              <Table size="small" rowKey="id" dataSource={keys} columns={[
                { title: t('name'), dataIndex: 'name' },
                { title: t('private_path'), dataIndex: 'private_key_path' },
                { title: t('fingerprint'), dataIndex: 'fingerprint' },
                { title: t('created'), dataIndex: 'created_at' },
              ]} />
            </Space>
          </Card>
        </Col>
        <Col span={24}>
          <Card title={t('authorized_keys_audit')} className="soft-card table-card">
            <Table size="small" rowKey={(row) => `${row.host_alias}-${row.fingerprint}-${row.comment}`} dataSource={authz} columns={[
              { title: t('host'), dataIndex: 'host_alias' },
              { title: t('user'), dataIndex: 'ssh_user' },
              { title: t('type'), dataIndex: 'key_type' },
              { title: t('fingerprint'), dataIndex: 'fingerprint' },
              { title: t('comment'), dataIndex: 'comment' },
            ]} />
          </Card>
        </Col>
        {isAdmin && <Col span={24}>
          <Card title={t('backup_runs')} className="soft-card table-card">
            <Table
              size="small"
              rowKey="id"
              dataSource={settings?.backup_runs || []}
              columns={[
                { title: 'ID', dataIndex: 'id', width: 80 },
                { title: t('status'), dataIndex: 'status', render: (v) => <Tag color={v === 'success' ? 'green' : v === 'error' ? 'red' : 'blue'}>{v}</Tag> },
                { title: t('message'), dataIndex: 'message' },
                { title: t('started'), dataIndex: 'started_at' },
                { title: t('finished'), dataIndex: 'finished_at' },
              ]}
            />
          </Card>
        </Col>}
      </Row>
    </>
  );
}

function GenericTable({ rows }: { rows: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  const columns = [
    { title: t('name'), dataIndex: 'name', render: (v: any, row: any) => v || row.host || row.identity || '-' },
    { title: t('primary'), render: (_: any, row: any) => row.host_name || row.hostname || row.endpoint || row.user || row.owner || '-' },
    { title: t('network_target'), render: (_: any, row: any) => row.network || row.target || row.host || '-' },
    { title: t('tags'), dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
  ];
  return (
    <Card className="soft-card table-card">
      <Table size="small" rowKey={(row) => row.name || `${row.host}-${row.user}-${row.identity}`} dataSource={rows} columns={columns} />
    </Card>
  );
}

function TagList({ tags }: { tags?: string[] }) {
  const { t } = useTranslation();
  if (!tags?.length) return <Text type="secondary">-</Text>;
  return (
    <>
      {tags.map((tag) => (
        <Tag color={tagColor(tag)} key={tag}>{displayTag(tag, t)}</Tag>
      ))}
    </>
  );
}

function primaryAlias(row: any) {
  return row.aliases?.[0] || row.name || '-';
}

function emptyToNull(value: unknown) {
  const text = String(value ?? '').trim();
  return text ? text : null;
}

function subnetKeys(host: string) {
  const parts = host.split('.');
  if (parts.length === 4 && parts.every((part) => /^\d+$/.test(part) && Number(part) >= 0 && Number(part) <= 255)) {
    return [
      `${parts[0]}.${parts[1]}.${parts[2]}.0/24`,
      `${parts[0]}.${parts[1]}.0.0/16`,
      `${parts[0]}.0.0.0/8`,
    ];
  }
  return [host ? 'dns/non-ip' : 'unknown'];
}

function subnetOptions(rows: Array<Record<string, any>>) {
  const counts = new Map<string, number>();
  for (const row of rows) {
    for (const key of subnetKeys(row.host_name || row.hostname || primaryAlias(row))) {
      counts.set(key, (counts.get(key) || 0) + 1);
    }
  }
  return Array.from(counts.entries())
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([value, count]) => ({ value, label: `${value} (${count})` }));
}

function routerHost(row: any) {
  return row.hostname || row.host_name || primaryAlias(row);
}

function tagColor(tag: string) {
  if (tag === 'cannot-login') return 'red';
  if (tag === 'can-login') return 'green';
  if (tag === 'archived') return 'default';
  if (tag.startsWith('addr:')) return tag.endsWith('dynamic') ? 'green' : 'gold';
  if (tag.startsWith('if:')) return networkKindColor(tag.slice(3));
  if (tag.startsWith('distro:')) return 'geekblue';
  if (tag.startsWith('source:')) return 'purple';
  if (tag.startsWith('source-host:')) return 'cyan';
  if (tag === 'merged') return 'gold';
  if (tag === 'nested-import') return 'orange';
  return 'default';
}

function displayTag(tag: string, t: (key: string, options?: any) => string) {
  if (tag.startsWith('addr:')) return displayAddressSource(tag.slice(5), t);
  if (tag.startsWith('if:')) return displayNetworkKind(tag.slice(3), t);
  if (tag.startsWith('source:')) return `${t('tag_source')}: ${tag.slice(7)}`;
  if (tag.startsWith('source-host:')) return `${t('tag_source_host')}: ${tag.slice(12)}`;
  if (tag.startsWith('source-user:')) return `${t('tag_source_user')}: ${tag.slice(12)}`;
  if (tag.startsWith('source-port:')) return `${t('tag_source_port')}: ${tag.slice(12)}`;
  if (tag.startsWith('distro:')) return `${t('tag_distro')}: ${tag.slice(7)}`;
  const normalized = tag.replaceAll('-', '_');
  const key = `tag_${normalized}`;
  const translated = t(key);
  return translated === key ? tag : translated;
}

function networkKindColor(kind?: string) {
  if (kind === 'pppoe') return 'magenta';
  if (kind === 'vpn') return 'purple';
  if (kind === 'bridge') return 'cyan';
  if (kind === 'vlan') return 'orange';
  if (kind === 'wifi') return 'green';
  return 'blue';
}

function displayNetworkKind(kind: string, t: (key: string, options?: any) => string) {
  const key = `if_${kind}`;
  const translated = t(key);
  return translated === key ? kind : translated;
}

function displayAddressSource(source: string, t: (key: string, options?: any) => string) {
  const key = `addr_${source}`;
  const translated = t(key);
  return translated === key ? source : translated;
}

function clientSourceColor(source?: string) {
  if (source === 'dhcp-lease') return 'green';
  if (source === 'odhcpd-lease') return 'geekblue';
  if (source === 'neighbor') return 'blue';
  if (source === 'arp') return 'orange';
  return 'default';
}

function displayClientSource(source: string, t: (key: string, options?: any) => string) {
  const key = `client_source_${source.replaceAll('-', '_')}`;
  const translated = t(key);
  return translated === key ? source : translated;
}

function tagOptions(rows: Array<Record<string, any>>, t: (key: string, options?: any) => string) {
  const counts = new Map<string, number>();
  for (const row of rows) {
    for (const tag of row.tags || []) {
      counts.set(tag, (counts.get(tag) || 0) + 1);
    }
  }
  return Array.from(counts.entries())
    .sort(([a], [b]) => displayTag(a, t).localeCompare(displayTag(b, t)))
    .map(([value, count]) => ({ value, label: `${displayTag(value, t)} (${count})` }));
}

function issueSuggestion(code: string, t: (key: string, options?: any) => string) {
  const key = `suggest_${code}`;
  const translated = t(key);
  return translated === key ? t('suggest_default') : translated;
}

function issueActionOptions(code: string, t: (key: string, options?: any) => string) {
  if (code === 'missing_identity' || code === 'missing_trust_identity') {
    return [
      { value: 'open_settings', label: t('action_open_settings') },
      { value: 'backup_config', label: t('action_backup_config') },
      { value: 'mark_reviewed', label: t('action_mark_reviewed') },
    ];
  }
  if (code === 'duplicate_alias' || code === 'host_alias_empty' || code === 'host_name_empty') {
    return [
      { value: 'open_inventory', label: t('action_open_inventory') },
      { value: 'open_config', label: t('action_open_config') },
      { value: 'mark_reviewed', label: t('action_mark_reviewed') },
    ];
  }
  if (code === 'unsafe_host_key_checking') {
    return [
      { value: 'open_config', label: t('action_open_config') },
      { value: 'backup_config', label: t('action_backup_config') },
      { value: 'mark_reviewed', label: t('action_mark_reviewed') },
    ];
  }
  return [
    { value: 'open_inventory', label: t('action_open_inventory') },
    { value: 'mark_reviewed', label: t('action_mark_reviewed') },
  ];
}

export default App;
