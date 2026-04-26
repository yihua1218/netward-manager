import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  Avatar,
  Badge,
  Button,
  Card,
  Col,
  ConfigProvider,
  Dropdown,
  Input,
  Layout,
  List,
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
  Tooltip,
  Typography,
  message,
} from 'antd';
import {
  ApiOutlined,
  BranchesOutlined,
  BulbOutlined,
  CheckCircleOutlined,
  CloudServerOutlined,
  CodeOutlined,
  DashboardOutlined,
  DislikeOutlined,
  EditOutlined,
  FieldBinaryOutlined,
  GlobalOutlined,
  InfoCircleOutlined,
  KeyOutlined,
  LikeOutlined,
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
  UserOutlined,
  ClockCircleOutlined,
} from '@ant-design/icons';
import axios from 'axios';
import { useTranslation } from 'react-i18next';
import { useAuth } from './AuthContext';
import { TopologyPage } from './pages/TopologyPage';

const { Header, Content, Footer } = Layout;
const { Title, Paragraph, Text } = Typography;
const PATH_TO_KEY: Record<string, string> = {
  '/': 'dashboard',
  '/dashboard': 'dashboard',
  '/inventory': 'inventory',
  '/topology': 'networks',
  '/config': 'settings',
  '/networks': 'networks',
  '/validation': 'validation',
  '/assistant': 'assistant',
  '/settings': 'settings',
  '/about': 'about',
  '/login': 'dashboard',
};
const KEY_TO_PATH: Record<string, string> = {
  dashboard: '/dashboard',
  inventory: '/inventory',
  networks: '/networks',
  validation: '/validation',
  assistant: '/assistant',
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
  router_topology: Array<Record<string, any>>;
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
type ProblemReport = {
  id: string;
  owner_email?: string;
  category: string;
  subject: string;
  details: string;
  status: string;
  read_at?: string;
  handled_at?: string;
  admin_reply?: string;
  created_at: string;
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
  const { t, i18n } = useTranslation();
  const { user, loading: authLoading, requestMagicLink, verifyToken, refreshUser, logout, authParams } = useAuth();
  const [active, setActive] = useState(PATH_TO_KEY[window.location.pathname] || 'dashboard');
  const [inventory, setInventory] = useState<Inventory>(emptyInventory);
  const [networkReport, setNetworkReport] = useState<NetworkReport>({ networks: [], routes: [], vpns: [], router_clients: [], router_topology: [] });
  const [summary, setSummary] = useState<Summary | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [problemReports, setProblemReports] = useState<ProblemReport[]>([]);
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
        setNetworkReport({ networks: [], routes: [], vpns: [], router_clients: [], router_topology: [] });
        setConfig('');
        setDiff('');
        setSettings(null);
        setProblemReports([]);
        return;
      }

      const [inventoryRes, networkRes, previewRes, diffRes, reportsRes] = await Promise.all([
        axios.get('/api/inventory', { params: authParams() }),
        axios.get('/api/networks', { params: authParams() }),
        axios.get('/api/config/preview', { params: authParams() }),
        axios.get('/api/config/diff', { params: authParams() }),
        axios.get('/api/problem-reports', { params: authParams() }),
      ]);
      setInventory(inventoryRes.data);
      setNetworkReport(networkRes.data || { networks: [], routes: [], vpns: [], router_clients: [], router_topology: [] });
      setConfig(previewRes.data.config || '');
      setDiff(diffRes.data.diff || '');
      setProblemReports(reportsRes.data.reports || []);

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

  const navigateTo = (key: string) => {
    setActive(key);
    window.history.pushState({}, '', KEY_TO_PATH[key] || '/dashboard');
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

  const changeLanguage = async (lng: string) => {
    i18n.changeLanguage(lng);
    if (!user) {
      localStorage.setItem('i18n_lang', lng);
      return;
    }

    try {
      await axios.put('/api/user-settings', { key: 'preferred_language', value: lng }, { params: authParams() });
      await refreshUser();
    } catch {
      message.error(t('language_update_failed'));
    }
  };

  useEffect(() => {
    if (user?.preferred_language) {
      i18n.changeLanguage(user.preferred_language);
    }
  }, [i18n, user?.preferred_language]);

  const languageMenu = {
    items: [
      { key: 'en', label: 'English', onClick: () => changeLanguage('en') },
      { key: 'zh-TW', label: '繁體中文', onClick: () => changeLanguage('zh-TW') },
    ],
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
      { key: 'networks', icon: <BranchesOutlined />, label: t('networks') },
      { key: 'validation', icon: <CheckCircleOutlined />, label: t('validation') },
    ] : []),
    { key: 'assistant', icon: <RobotOutlined />, label: t('assistant') },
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
              navigateTo(item.key);
            }}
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
                {t('login')}
              </Button>
            </Space.Compact>
          )}
          <Dropdown menu={languageMenu} placement="bottomRight">
            <Button type="text" icon={<GlobalOutlined />}>{i18n.language === 'en' ? 'EN' : '繁中'}</Button>
          </Dropdown>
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
              reports={problemReports}
              isAdmin={user?.role === 'admin'}
              onOpenValidation={() => navigateTo('validation')}
              onRefresh={load}
            />
          )}
          {active === 'assistant' && <AssistantPage />}
          {active === 'inventory' && user && <InventoryView inventory={inventory} />}
          {active === 'networks' && user && <NetworksPage report={networkReport} />}
          {active === 'validation' && user && <ValidationView issues={issues} />}
          {active === 'settings' && user && <SettingsView settings={settings} onRunBackup={load} email={user.email} isAdmin={user.role === 'admin'} config={config} diff={diff} inventory={inventory} networkReport={networkReport} />}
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
  reports,
  isAdmin,
  onOpenValidation,
  onRefresh,
}: {
  metrics: Array<{ title: string; value: number; icon: React.ReactNode }>;
  errorCount: number;
  warningCount: number;
  inventory: Inventory;
  isGuest: boolean;
  reports: ProblemReport[];
  isAdmin?: boolean;
  onOpenValidation: () => void;
  onRefresh: () => void;
}) {
  const { t } = useTranslation();
  const { authParams } = useAuth();
  const [reportReplies, setReportReplies] = useState<Record<string, string>>({});
  const unreadReports = reports.filter((report) => !report.read_at).length;
  const openReports = reports.filter((report) => report.status !== 'closed' && report.status !== 'handled').length;
  const updateReport = async (report: ProblemReport, status: string, adminReply?: string) => {
    await axios.put(`/api/problem-reports/${report.id}`, {
      status,
      admin_reply: adminReply,
      mark_read: true,
      mark_handled: status === 'handled' || status === 'closed' || Boolean(adminReply?.trim()),
    }, { params: authParams() });
    message.success(t('report_updated'));
    onRefresh();
  };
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
        <Col xs={24} lg={15}>
          <Space direction="vertical" size="middle" style={{ width: '100%' }}>
            <Card title={t('readiness')} className="soft-card">
              <Space direction="vertical" size="middle" style={{ width: '100%' }}>
                <Button type="link" className="inline-status-link" disabled={isGuest} onClick={onOpenValidation}>
                  <Badge status={errorCount ? 'error' : 'success'} text={errorCount ? t('blocking_issues_count', { count: errorCount }) : t('no_blocking_issues')} />
                </Button>
                <Button type="link" className="inline-status-link" disabled={isGuest} onClick={onOpenValidation}>
                  <Badge status={warningCount ? 'warning' : 'success'} text={warningCount ? t('warnings_count', { count: warningCount }) : t('no_warnings')} />
                </Button>
                <Text type="secondary">{t('database_hint')}</Text>
              </Space>
            </Card>
            {!isGuest && (
              <Card title="Recent Inventory" className="soft-card table-card">
                <Table
                  size="small"
                  rowKey="name"
                  pagination={false}
                  dataSource={[...inventory.hosts, ...inventory.routers].slice(0, 8)}
                  columns={[
                    { title: t('host'), dataIndex: 'host_name', render: (v, row) => v || row.hostname || '-' },
                    { title: t('networks'), dataIndex: 'network', render: (v) => v || '-' },
                    { title: t('tags'), dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
                  ]}
                  expandable={{
                    expandedRowRender: (row) => (
                      <Space direction="vertical" style={{ width: '100%' }}>
                        <Text><strong>{t('name')}:</strong> {row.name || '-'}</Text>
                        {row.aliases?.length && <Text><strong>{t('alias')}:</strong> {row.aliases.join(', ')}</Text>}
                        {row.notes && <Text>{row.notes}</Text>}
                      </Space>
                    ),
                  }}
                />
              </Card>
            )}
          </Space>
        </Col>
        <Col xs={24} lg={15}>
          <Space direction="vertical" size="middle" style={{ width: '100%' }}>
            {!isGuest && (
              <Card title={isAdmin ? t('all_problem_reports') : t('my_problem_reports')} className="soft-card table-card">
                <Table
                  size="small"
                  rowKey="id"
                  pagination={{ pageSize: 4 }}
                  scroll={{ x: 720 }}
                  dataSource={reports.slice(0, 20)}
                  columns={[
                    ...(isAdmin ? [{ title: t('user'), dataIndex: 'owner_email', ellipsis: true, width: 160, render: (v: string) => v || t('guest_view') }] : []),
                    { title: t('report_subject'), dataIndex: 'subject', ellipsis: true, width: 190 },
                    { title: t('status'), dataIndex: 'status', width: 110, render: (v: string) => <Tag color={reportStatusColor(v)}>{displayReportStatus(v, t)}</Tag> },
                    ...(isAdmin ? [{
                      title: t('suggested_action'),
                      width: 250,
                      render: (_: unknown, row: ProblemReport) => (
                        <Space wrap>
                          <Button size="small" onClick={() => updateReport(row, 'read')}>{t('mark_read')}</Button>
                          <Button size="small" onClick={() => updateReport(row, 'handled')}>{t('mark_handled')}</Button>
                        </Space>
                      ),
                    }] : []),
                  ]}
                  expandable={{
                    expandedRowRender: (row) => (
                      <Space direction="vertical" style={{ width: '100%' }}>
                        <Text>{row.details}</Text>
                        {row.admin_reply && <Alert type="success" showIcon message={t('admin_reply')} description={row.admin_reply} />}
                        <Text type="secondary">{`${t('created')}: ${row.created_at}`}</Text>
                        {isAdmin && (
                          <Space.Compact style={{ width: '100%' }}>
                            <Input
                              value={reportReplies[row.id] ?? row.admin_reply ?? ''}
                              onChange={(event) => setReportReplies((prev) => ({ ...prev, [row.id]: event.target.value }))}
                              placeholder={t('admin_reply')}
                            />
                            <Button onClick={() => updateReport(row, 'handled', reportReplies[row.id] ?? row.admin_reply ?? '')}>{t('reply')}</Button>
                          </Space.Compact>
                        )}
                      </Space>
                    ),
                  }}
                />
                <Space wrap style={{ padding: 12 }}>
                  <Tag color={unreadReports ? 'red' : 'green'}>{t('unread_reports_count', { count: unreadReports })}</Tag>
                  <Tag color={openReports ? 'orange' : 'green'}>{t('open_reports_count', { count: openReports })}</Tag>
                </Space>
              </Card>
            )}
          </Space>
        </Col>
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
        <Col xs={24} lg={12}>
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
        <Col xs={24} lg={12}>
          <Card className="soft-card" title={t('faq')}>
            <Space direction="vertical" style={{ width: '100%' }}>
              <Alert
                type="info"
                showIcon
                message="missing_identity"
                description={t('faq_missing_identity')}
              />
            </Space>
          </Card>
        </Col>
      </Row>
    </Space>
  );
}

type AssistantMessage = {
  id: string;
  sender: 'ai' | 'user';
  text: string;
  timestamp?: string;
  tokens?: number;
  duration_ms?: number;
  finish_reason?: string;
  source?: string;
  feedback?: 'up' | 'down';
  feedback_submitted?: boolean;
  debug?: any;
};

const ASSISTANT_STORAGE_KEY_PREFIX = 'netward_assistant_chat_';
const ASSISTANT_GUEST_NAME_KEY = 'netward_assistant_guest_name';

function AssistantPage() {
  const { t } = useTranslation();
  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <div className="page-title">
        <Title level={2}>{t('assistant')}</Title>
        <Paragraph type="secondary">{t('assistant_scope')}</Paragraph>
      </div>
      <AssistantCard />
    </Space>
  );
}

function AssistantCard({ compact = false }: { compact?: boolean }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const [messages, setMessages] = useState<AssistantMessage[]>([]);
  const [input, setInput] = useState('');
  const [loading, setLoading] = useState(false);
  const [guestName, setGuestName] = useState(() => localStorage.getItem(ASSISTANT_GUEST_NAME_KEY) || '');
  const [nameModalOpen, setNameModalOpen] = useState(false);
  const [tempName, setTempName] = useState(guestName);
  const [feedbackModalOpen, setFeedbackModalOpen] = useState(false);
  const [feedbackMessageId, setFeedbackMessageId] = useState<string | null>(null);
  const [feedbackSuggestion, setFeedbackSuggestion] = useState('');
  const [submittingFeedback, setSubmittingFeedback] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const saved = loadAssistantMessages(user?.email);
    if (saved.length) {
      setMessages(saved);
      return;
    }
    setMessages([{
      id: createMessageId(),
      sender: 'ai',
      text: t('assistant_greeting'),
      timestamp: new Date().toISOString(),
    }]);
  }, [t, user?.email]);

  useEffect(() => {
    if (messages.length) {
      localStorage.setItem(assistantStorageKey(user?.email), JSON.stringify(messages));
    }
  }, [messages, user?.email]);

  useEffect(() => {
    if (listRef.current) {
      listRef.current.scrollTop = listRef.current.scrollHeight;
    }
  }, [messages]);

  const send = async () => {
    const text = input.trim();
    if (!text) return;
    setMessages((prev) => [...prev, { id: createMessageId(), sender: 'user', text, timestamp: new Date().toISOString() }]);
    setInput('');
    setLoading(true);
    try {
      const res = await axios.post('/api/assistant/chat', {
        email: user?.email,
        message: text,
        guest_name: !user ? guestName : undefined,
      });
      setMessages((prev) => [...prev, {
        id: createMessageId(),
        sender: 'ai',
        text: res.data.reply || t('assistant_fallback'),
        timestamp: res.data.timestamp || new Date().toISOString(),
        tokens: res.data.total_tokens,
        duration_ms: res.data.duration_ms,
        finish_reason: res.data.finish_reason,
        source: res.data.source,
        debug: res.data,
      }]);
    } catch {
      setMessages((prev) => [...prev, { id: createMessageId(), sender: 'ai', text: t('assistant_fallback'), timestamp: new Date().toISOString() }]);
    } finally {
      setLoading(false);
    }
  };

  const saveGuestName = () => {
    localStorage.setItem(ASSISTANT_GUEST_NAME_KEY, tempName);
    setGuestName(tempName);
    setNameModalOpen(false);
  };

  const submitFeedback = async (target: AssistantMessage, rating: 'up' | 'down', suggestion?: string) => {
    try {
      await axios.post('/api/assistant/feedback', {
        email: user?.email,
        ai_reply: target.text,
        rating,
        suggestion,
      });
      setMessages((prev) => prev.map((msg) => msg.id === target.id ? { ...msg, feedback: rating, feedback_submitted: true } : msg));
      message.success(t('assistant_feedback_saved'));
    } catch {
      message.error(t('assistant_feedback_failed'));
    }
  };

  const onFeedbackClick = (target: AssistantMessage, rating: 'up' | 'down') => {
    if (target.feedback_submitted) return;
    if (rating === 'up') {
      submitFeedback(target, 'up');
      return;
    }
    setFeedbackMessageId(target.id);
    setFeedbackSuggestion('');
    setFeedbackModalOpen(true);
  };

  const submitDownFeedback = async (withSuggestion: boolean) => {
    const target = messages.find((msg) => msg.id === feedbackMessageId && msg.sender === 'ai');
    if (!target) {
      setFeedbackModalOpen(false);
      return;
    }
    setSubmittingFeedback(true);
    await submitFeedback(target, 'down', withSuggestion ? feedbackSuggestion.trim() || undefined : undefined);
    setSubmittingFeedback(false);
    setFeedbackModalOpen(false);
    setFeedbackMessageId(null);
    setFeedbackSuggestion('');
  };

  const cardTitle = (
    <div className="assistant-title">
      <Space>
        <RobotOutlined />
        <span>{t('assistant')}</span>
        {!user && <Tag>{t('guest_view')}</Tag>}
      </Space>
      {!user && (
        <Button
          type="text"
          size="small"
          icon={<EditOutlined />}
          onClick={() => { setTempName(guestName); setNameModalOpen(true); }}
        >
          {guestName ? guestName : t('set_nickname')}
        </Button>
      )}
    </div>
  );

  return (
    <Card
      className="soft-card assistant-card"
      title={cardTitle}
      style={{ height: compact ? 520 : '70vh' }}
      styles={{ body: { height: compact ? 456 : 'calc(70vh - 58px)', display: 'flex', flexDirection: 'column', padding: 0, overflow: 'hidden' } }}
    >
      <div ref={listRef} className="assistant-list">
        <List
          itemLayout="horizontal"
          dataSource={messages}
          renderItem={(msg) => {
            const timeStr = msg.timestamp ? new Date(msg.timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false }) : '';
            const speed = msg.tokens && msg.duration_ms ? (msg.tokens / (msg.duration_ms / 1000)).toFixed(1) : null;
            const durationSec = msg.duration_ms ? (msg.duration_ms / 1000).toFixed(2) : null;
            return (
              <List.Item className={`assistant-list-item ${msg.sender === 'user' ? 'from-user' : 'from-ai'}`}>
                <div className="assistant-message-row">
                  <Avatar
                    icon={msg.sender === 'ai' ? <RobotOutlined /> : <UserOutlined />}
                    className={msg.sender === 'ai' ? 'assistant-avatar-ai' : 'assistant-avatar-user'}
                  />
                  <div className="assistant-message-stack">
                    <div className="assistant-bubble">
                      <MessageContent text={msg.text} />
                    </div>
                    <Space size={6} wrap className="assistant-meta">
                      {msg.sender === 'ai' && msg.debug && (
                        <Tooltip title={<pre style={{ margin: 0, fontSize: 11, maxHeight: 360, overflow: 'auto' }}>{JSON.stringify(msg.debug, null, 2)}</pre>} overlayStyle={{ maxWidth: 560 }}>
                          <BulbOutlined />
                        </Tooltip>
                      )}
                      <span>{timeStr}</span>
                      {msg.sender === 'ai' && speed && <Tag bordered={false} icon={<DashboardOutlined />}>{speed} tok/sec</Tag>}
                      {msg.sender === 'ai' && !!msg.tokens && <Tag bordered={false} icon={<FieldBinaryOutlined />}>{msg.tokens} tokens</Tag>}
                      {msg.sender === 'ai' && durationSec && <Tag bordered={false} icon={<ClockCircleOutlined />}>{durationSec}s</Tag>}
                      {msg.sender === 'ai' && msg.source && <Tag bordered={false}>{msg.source}</Tag>}
                      {msg.sender === 'ai' && (
                        <Space size={2}>
                          <Button type={msg.feedback === 'up' ? 'primary' : 'text'} size="small" icon={<LikeOutlined />} disabled={msg.feedback_submitted} onClick={() => onFeedbackClick(msg, 'up')} />
                          <Button type={msg.feedback === 'down' ? 'primary' : 'text'} danger={msg.feedback === 'down'} size="small" icon={<DislikeOutlined />} disabled={msg.feedback_submitted} onClick={() => onFeedbackClick(msg, 'down')} />
                        </Space>
                      )}
                    </Space>
                  </div>
                </div>
              </List.Item>
            );
          }}
        />
      </div>
      <div className="assistant-input">
        <Input.Search
          placeholder={loading ? t('assistant_waiting') : t('assistant_placeholder')}
          enterButton={<Button type="primary" icon={<SendOutlined />} loading={loading} />}
          size="large"
          value={input}
          onChange={(event) => setInput(event.target.value)}
          onSearch={send}
          disabled={loading}
        />
      </div>
      <Modal title={t('set_nickname')} open={nameModalOpen} onOk={saveGuestName} onCancel={() => setNameModalOpen(false)} okText={t('save')} cancelText={t('cancel')}>
        <Input value={tempName} onChange={(event) => setTempName(event.target.value)} onPressEnter={saveGuestName} autoFocus />
        <Paragraph type="secondary" style={{ marginTop: 12 }}>{t('nickname_hint')}</Paragraph>
      </Modal>
      <Modal
        title={t('assistant_feedback_title')}
        open={feedbackModalOpen}
        onCancel={() => submitDownFeedback(false)}
        footer={[
          <Button key="skip" disabled={submittingFeedback} onClick={() => submitDownFeedback(false)}>{t('skip_suggestion')}</Button>,
          <Button key="submit" type="primary" loading={submittingFeedback} onClick={() => submitDownFeedback(true)}>{t('submit_feedback')}</Button>,
        ]}
      >
        <Paragraph>{t('assistant_feedback_prompt')}</Paragraph>
        <Input.TextArea rows={4} value={feedbackSuggestion} onChange={(event) => setFeedbackSuggestion(event.target.value)} placeholder={t('assistant_feedback_placeholder')} />
      </Modal>
    </Card>
  );
}

function createMessageId() {
  return `${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

function assistantStorageKey(email?: string) {
  return `${ASSISTANT_STORAGE_KEY_PREFIX}${email || 'guest'}`;
}

function loadAssistantMessages(email?: string): AssistantMessage[] {
  try {
    const raw = localStorage.getItem(assistantStorageKey(email));
    if (!raw) return [];
    const parsed = JSON.parse(raw) as AssistantMessage[];
    return parsed.map((msg) => ({ ...msg, id: msg.id || createMessageId() }));
  } catch {
    return [];
  }
}

function MessageContent({ text }: { text: string }) {
  const elements: React.ReactNode[] = [];
  let listItems: React.ReactNode[] = [];
  const flushList = () => {
    if (!listItems.length) return;
    elements.push(<ul key={`list-${elements.length}`} className="assistant-markdown-list">{listItems}</ul>);
    listItems = [];
  };

  text.split('\n').forEach((line, index) => {
    const trimmed = line.trim();
    if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
      listItems.push(<li key={`li-${index}`}>{renderInlineMarkdown(trimmed.slice(2))}</li>);
      return;
    }
    flushList();
    if (!trimmed) {
      elements.push(<div key={`br-${index}`} className="assistant-markdown-break" />);
    } else {
      elements.push(<div key={`line-${index}`}>{renderInlineMarkdown(line)}</div>);
    }
  });
  flushList();
  return <>{elements}</>;
}

function renderInlineMarkdown(text: string): React.ReactNode[] {
  return text.split(/(\*\*[^*]+\*\*|\*[^*]+\*)/g).map((part, index) => {
    if (part.startsWith('**') && part.endsWith('**')) return <strong key={index}>{part.slice(2, -2)}</strong>;
    if (part.startsWith('*') && part.endsWith('*')) return <em key={index}>{part.slice(1, -1)}</em>;
    return <span key={index}>{part}</span>;
  });
}

function InventoryView({ inventory }: { inventory: Inventory }) {
  const { t } = useTranslation();
  return (
    <>
      <Title level={2}>{t('inventory')}</Title>
      <Tabs
        items={[
          { key: 'hosts', label: t('ssh_hosts'), children: <SshHostsView rows={inventory.hosts} /> },
          { key: 'routers', label: t('routers'), children: <RoutersView rows={inventory.routers} /> },
          { key: 'identities', label: t('identities'), children: <IdentitiesView rows={inventory.identities} /> },
          { key: 'trust', label: t('trust_links'), children: <GenericTable rows={inventory.trust_relationships} /> },
        ]}
      />
    </>
  );
}

function NetworksPage({ report }: { report: NetworkReport }) {
  const { t } = useTranslation();
  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <div className="page-title">
        <Title level={2}>{t('networks')}</Title>
        <Paragraph type="secondary">{t('network_identity_hint')}</Paragraph>
      </div>
      <NetworksView report={report} />
    </Space>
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

function usePersistentSshProbeJob(
  userEmail: string | undefined,
  authParams: () => Record<string, string>,
) {
  const [busy, setBusy] = useState(false);
  const [probeJob, setProbeJob] = useState<any | null>(null);
  const timerRef = useRef<number | null>(null);
  const storageKey = `netward:ssh-probe-job:${userEmail || 'anonymous'}`;

  const stopPolling = (clearStored: boolean) => {
    if (timerRef.current) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    setBusy(false);
    if (clearStored) {
      localStorage.removeItem(storageKey);
    }
  };

  const pollProbe = (jobId: string, announceFinished = true) => {
    localStorage.setItem(storageKey, jobId);
    setBusy(true);
    if (timerRef.current) {
      window.clearInterval(timerRef.current);
    }

    const check = async () => {
      try {
        const res = await axios.get('/api/ssh-hosts/probe-status', { params: { ...authParams(), job_id: jobId } });
        setProbeJob(res.data);
        if (res.data.status === 'finished') {
          stopPolling(true);
          if (announceFinished) {
            message.success(`Probe complete: ${res.data.success} success, ${res.data.failed} failed.`);
            window.location.reload();
          }
        }
      } catch {
        stopPolling(true);
      }
    };

    check();
    timerRef.current = window.setInterval(check, 700);
  };

  useEffect(() => {
    const storedJobId = localStorage.getItem(storageKey);
    if (storedJobId) {
      pollProbe(storedJobId);
    }
    return () => {
      if (timerRef.current) {
        window.clearInterval(timerRef.current);
      }
    };
  }, [storageKey]);

  return { busy, setBusy, probeJob, pollProbe };
}

function NetworksView({ report }: { report: NetworkReport }) {
  const { t } = useTranslation();
  const [familyFilter, setFamilyFilter] = useState('all');
  const visibleReportNetworks = (report.networks || []).filter((network) => !isHiddenInfrastructureNetwork(network));
  const hiddenHostIds = new Set(
    (report.networks || [])
      .filter((network) => isHiddenInfrastructureNetwork(network))
      .flatMap((network) => (network.hosts || []).map((host: any) => host.host_id)),
  );
  const networks = visibleReportNetworks.filter((network) => familyFilter === 'all' || network.ip_family === familyFilter);
  const defaultRoutes = (report.routes || []).filter((route) => route.destination === 'default' && !isHiddenInfrastructureRoute(route, hiddenHostIds));

  return (
    <Tabs
      items={[
        {
          key: 'topology',
          label: t('network_topology'),
          children: (
            <Tabs
              defaultActiveKey="graph"
              items={[
                { key: 'graph', label: t('topology_graph'), children: <TopologyPage embedded /> },
                {
                  key: 'list',
                  label: t('topology_table'),
                  children: (
                    <NetworkTopologyList
                      networks={networks}
                      defaultRoutes={defaultRoutes}
                      familyFilter={familyFilter}
                      setFamilyFilter={setFamilyFilter}
                    />
                  ),
                },
              ]}
            />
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
        {
          key: 'router-topology',
          label: t('router_topology_observations'),
          children: <RouterTopologyObservationsView rows={report.router_topology || []} />,
        },
      ]}
    />
  );
}

function NetworkTopologyList({
  networks,
  defaultRoutes,
  familyFilter,
  setFamilyFilter,
}: {
  networks: Array<Record<string, any>>;
  defaultRoutes: Array<Record<string, any>>;
  familyFilter: string;
  setFamilyFilter: (value: string) => void;
}) {
  const { t } = useTranslation();
  return (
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
      <Card title={t('topology_table')} className="soft-card">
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
  );
}

function NetworkTopologyGraph({ networks, routes, vpns }: { networks: Array<Record<string, any>>; routes: Array<Record<string, any>>; vpns: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  const internetRouters = new Set(
    routes
      .filter((route) => !route.gateway_ip || ['pppoe', 'vpn'].includes(route.route_kind))
      .map((route) => route.host_alias)
      .filter(Boolean),
  );
  const routers = Array.from(new Set([
    ...routes.map((route) => route.host_alias).filter(Boolean),
    ...networks.flatMap((network) => (network.hosts || []).map((host: any) => host.host_alias).filter(Boolean)),
    ...vpns.map((vpn) => vpn.host_alias).filter(Boolean),
  ])).slice(0, 18);
  const visibleNetworks = networks.slice(0, 12);
  const vpnLinks = vpns.filter((vpn) => isOpenVpnEnabled(vpn)).slice(0, 10);

  return (
    <div className="network-graph">
      <div className="graph-column">
        <div className="graph-node internet-node">{t('internet')}</div>
      </div>
      <div className="graph-column router-column">
        {routers.map((router) => {
          const route = routes.find((item) => item.host_alias === router);
          const directInternet = internetRouters.has(router);
          const kind = route?.route_kind || 'ethernet';
          return (
            <div key={router} className="router-graph-row">
              <span className={`graph-edge ${directInternet ? 'internet-edge' : 'lan-edge'} ${graphEdgeClass(kind)}`} />
              <div className="graph-node router-node">
                <CloudServerOutlined />
                <span>{router}</span>
                {directInternet ? <Tag color="green">{t('internet')}</Tag> : <Tag>{t('via_lan')}</Tag>}
              </div>
            </div>
          );
        })}
        {!routers.length && <Text type="secondary">{t('no_network_probe_data')}</Text>}
      </div>
      <div className="graph-column network-column">
        {visibleNetworks.map((network) => {
          const kinds = network.interface_kinds || [];
          const edgeKind = kinds.includes('wifi') ? 'wifi' : kinds.includes('vpn') ? 'vpn' : kinds.includes('pppoe') ? 'pppoe' : 'ethernet';
          return (
            <div key={network.key} className="network-graph-row">
              <span className={`graph-edge ${graphEdgeClass(edgeKind)}`} />
              <div className="graph-node subnet-node">
                <Text strong>{network.network_cidr}</Text>
                <Text type="secondary">{network.gateway_ip || t('no_direct_internet')}</Text>
                <Space wrap size={4}>
                  {kinds.map((kind: string) => <Tag key={kind} color={networkKindColor(kind)}>{displayNetworkKind(kind, t)}</Tag>)}
                </Space>
              </div>
            </div>
          );
        })}
      </div>
      {!!vpnLinks.length && (
        <div className="graph-vpn-layer">
          <Text strong>{t('vpn_tunnels')}</Text>
          <Space wrap>
            {vpnLinks.map((vpn) => (
              <Tag key={`${vpn.host_alias}-${vpn.config_path}`} color="purple">
                {vpn.host_alias} ⇢ {vpn.remote || vpn.tunnel_network || vpn.mode || 'OpenVPN'}
              </Tag>
            ))}
          </Space>
        </div>
      )}
    </div>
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

function RouterTopologyObservationsView({ rows }: { rows: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card title={t('router_topology_observations')} className="soft-card table-card">
        <Table
          size="small"
          rowKey={(row, index) => `${row.router_alias}-${row.source}-${row.local_interface}-${row.mac_address}-${row.raw_line}-${index}`}
          dataSource={rows}
          columns={[
            { title: t('router'), dataIndex: 'router_alias' },
            { title: t('source'), dataIndex: 'source', render: (v) => <Tag color={clientSourceColor(v)}>{displayClientSource(v, t)}</Tag> },
            { title: t('interface'), dataIndex: 'local_interface', render: (v) => v || '-' },
            { title: t('remote_chassis'), dataIndex: 'remote_chassis', render: (v) => v || '-' },
            { title: t('remote_port'), dataIndex: 'remote_port', render: (v) => v || '-' },
            { title: 'MAC', dataIndex: 'mac_address', render: (v) => v || '-' },
            { title: 'VLAN', dataIndex: 'vlan_id', render: (v) => v || '-' },
            { title: t('raw'), dataIndex: 'raw_line', ellipsis: true },
          ]}
        />
      </Card>
      {!rows.length && <Alert type="info" showIcon message={t('no_router_topology_observations')} />}
    </Space>
  );
}

function NetworkVpnView({ rows }: { rows: Array<Record<string, any>> }) {
  const { t } = useTranslation();
  const [visibility, setVisibility] = useState('enabled');
  const [hostFilter, setHostFilter] = useState<string[]>([]);
  const [modeFilter, setModeFilter] = useState<string[]>([]);
  const [statusFilter, setStatusFilter] = useState<string[]>([]);
  const [protoFilter, setProtoFilter] = useState<string[]>([]);
  const [search, setSearch] = useState('');

  const filteredRows = rows.filter((row) => {
    if (visibility === 'enabled' && !isOpenVpnEnabled(row)) return false;
    if (visibility === 'disabled' && isOpenVpnEnabled(row)) return false;
    if (hostFilter.length && !hostFilter.includes(row.host_alias || '')) return false;
    if (modeFilter.length && !modeFilter.includes(row.mode || 'unknown')) return false;
    if (statusFilter.length && !statusFilter.includes(row.status || 'unknown')) return false;
    if (protoFilter.length && !protoFilter.includes(row.proto || 'unknown')) return false;
    if (search.trim()) {
      const needle = search.trim().toLowerCase();
      const haystack = [
        row.host_alias,
        row.config_path,
        row.remote,
        row.tunnel_network,
        row.dev,
        ...(row.routes || []),
      ].filter(Boolean).join(' ').toLowerCase();
      if (!haystack.includes(needle)) return false;
    }
    return true;
  });

  const hostOptions = optionsWithCounts(rows, (row) => row.host_alias || '');
  const modeOptions = optionsWithCounts(rows, (row) => row.mode || 'unknown');
  const statusOptions = optionsWithCounts(rows, (row) => row.status || 'unknown');
  const protoOptions = optionsWithCounts(rows, (row) => row.proto || 'unknown');
  const groupedRows = groupOpenVpnRows(filteredRows);

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Card className="soft-card" title={t('filter_vpn')}>
        <Space wrap>
          <Select
            value={visibility}
            onChange={setVisibility}
            options={[
              { value: 'enabled', label: t('enabled_connections') },
              { value: 'disabled', label: t('disabled_connections') },
              { value: 'all', label: t('all_connections') },
            ]}
            style={{ width: 180 }}
          />
          <Select mode="multiple" placeholder={t('host_filter')} value={hostFilter} onChange={setHostFilter} options={hostOptions} style={{ minWidth: 220 }} />
          <Select mode="multiple" placeholder={t('mode_filter')} value={modeFilter} onChange={setModeFilter} options={modeOptions} style={{ minWidth: 180 }} />
          <Select mode="multiple" placeholder={t('status_filter')} value={statusFilter} onChange={setStatusFilter} options={statusOptions} style={{ minWidth: 180 }} />
          <Select mode="multiple" placeholder={t('proto_filter')} value={protoFilter} onChange={setProtoFilter} options={protoOptions} style={{ minWidth: 180 }} />
          <Input value={search} onChange={(event) => setSearch(event.target.value)} placeholder={t('search_vpn')} style={{ width: 280 }} />
        </Space>
      </Card>
      <Card title={t('openvpn_connections')} className="soft-card table-card">
        <Table
          size="small"
          rowKey={(row) => row.group_key}
          dataSource={groupedRows}
          expandable={{
            expandedRowRender: (group) => (
              <Space direction="vertical" style={{ width: '100%' }}>
                <Table
                  size="small"
                  pagination={false}
                  rowKey={(row: any) => `${row.host_alias}-${row.config_path}`}
                  dataSource={group.instances}
                  columns={[
                    { title: t('host'), dataIndex: 'host_alias' },
                    { title: t('status'), dataIndex: 'status', render: (v) => <Tag color={v === 'running' ? 'green' : v === 'detected' ? 'blue' : 'default'}>{v || '-'}</Tag> },
                    { title: t('enabled'), dataIndex: 'enabled', render: (v) => v || '-' },
                    { title: t('config_path'), dataIndex: 'config_path', ellipsis: true },
                    { title: t('proto'), dataIndex: 'proto', render: (v) => v || '-' },
                    { title: t('remote'), dataIndex: 'remote', render: (v) => v || '-' },
                    { title: t('routes'), dataIndex: 'routes', render: (items?: string[]) => (items || []).length ? (items || []).join(', ') : '-' },
                  ]}
                />
                <pre className="config-preview compact-preview">{group.instances.map((row: any) => `# ${row.host_alias} ${row.config_path}\n${row.raw_config || '-'}`).join('\n\n')}</pre>
              </Space>
            ),
          }}
          columns={[
            { title: t('vpn_service'), dataIndex: 'service_name', ellipsis: true },
            { title: t('source_hosts'), dataIndex: 'hosts', render: (hosts: string[]) => <Space wrap size={4}>{hosts.slice(0, 4).map((host) => <Tag key={host}>{host}</Tag>)}{hosts.length > 4 && <Tag>{`+${hosts.length - 4}`}</Tag>}</Space> },
            { title: t('mode'), dataIndex: 'mode', render: (v) => <Tag color={v === 'server' ? 'blue' : 'green'}>{v || '-'}</Tag> },
            { title: t('status'), dataIndex: 'status', render: (v) => <Tag color={v === 'running' ? 'green' : v === 'detected' ? 'blue' : 'default'}>{v || '-'}</Tag> },
            { title: t('enabled'), dataIndex: 'enabled', render: (v) => v || '-' },
            { title: t('configs_count'), dataIndex: 'configs_count' },
            { title: t('proto'), dataIndex: 'proto', render: (v) => v || '-' },
            { title: t('interface'), dataIndex: 'dev', render: (v) => v || '-' },
            { title: t('remote'), dataIndex: 'remote', render: (v) => v || '-' },
            { title: t('port'), dataIndex: 'local_port', render: (v) => v || '-' },
            { title: t('tunnel_network'), dataIndex: 'tunnel_network', render: (v) => v || '-' },
            { title: t('routes'), dataIndex: 'routes', render: (items?: string[]) => (items || []).length ? (items || []).join(', ') : '-' },
          ]}
        />
      </Card>
      {!groupedRows.length && <Alert type="info" showIcon message={t('no_openvpn_data')} />}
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
  const [groupFilter, setGroupFilter] = useState<HostGroup | null>(null);
  const [archiveFilter, setArchiveFilter] = useState('active');
  const [keyword, setKeyword] = useState('');
  const [mergeOpen, setMergeOpen] = useState(false);
  const [suggestionOpen, setSuggestionOpen] = useState(false);
  const [activeSuggestion, setActiveSuggestion] = useState<HostGroup | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [mergeValues, setMergeValues] = useState<Record<string, any>>({});
  const [newHost, setNewHost] = useState<Record<string, any>>({ ssh_port: 22, source_label: 'manual' });
  const { busy, setBusy, probeJob, pollProbe } = usePersistentSshProbeJob(user?.email, authParams);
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
  const displayRows = useMemo(() => groupSshHostRows(rows), [rows]);
  const selectedKeySet = useMemo(() => new Set(selected.map(String)), [selected]);
  const selectedRows = displayRows.filter((row) => (
    selectedKeySet.has(String(row.name)) ||
    (row.host_ids || [row.name]).some((id: string) => selectedKeySet.has(String(id)))
  ));
  const selectedHostIds = selectedRows.flatMap((row) => row.host_ids || [row.name]);
  const groupHostIds = useMemo(() => new Set(groupFilter?.host_ids || []), [groupFilter]);

  const filtered = displayRows.filter((row) => {
    const text = JSON.stringify(row).toLowerCase();
    const rowTags = (row.tags || []) as string[];
    const archived = rowTags.includes('archived');
    const rowSubnets = subnetKeys(row.host_name || primaryAlias(row));
    return (
      (!groupFilter || (row.host_ids || [row.name]).some((id: string) => groupHostIds.has(id))) &&
      (archiveFilter === 'all' || (archiveFilter === 'archived' ? archived : !archived)) &&
      (!keyword || text.includes(keyword.toLowerCase())) &&
      (!tagFilter.length || tagFilter.every((tag) => rowTags.includes(tag))) &&
      (!subnetFilter.length || subnetFilter.some((subnet) => rowSubnets.includes(subnet)))
    );
  });

  const applyGroupFilter = (group: HostGroup) => {
    setSelected(group.host_ids);
    setGroupFilter(group);
  };

  const clearGroupFilter = () => {
    setGroupFilter(null);
    setSelected([]);
  };

  const suggestionRows = activeSuggestion
    ? displayRows.filter((row) => (row.host_ids || [row.name]).some((id: string) => activeSuggestion.host_ids.includes(id)))
    : [];
  const suggestionHostIds = suggestionRows.flatMap((row) => row.host_ids || [row.name]);
  const suggestionProfiles = suggestionRows.flatMap((row) => row.profiles || []);

  const reviewSuggestion = (group: HostGroup) => {
    setActiveSuggestion(group);
    setSelected(group.host_ids);
    setGroupFilter(group);
    setSuggestionOpen(true);
  };

  const approveSuggestionMerge = async () => {
    if (!activeSuggestion || suggestionHostIds.length < 2) return;
    const first = suggestionRows[0];
    setBusy(true);
    try {
      await axios.post('/api/ssh-hosts/merge', {
        ids: suggestionHostIds,
        merged: {
          alias: primaryAlias(first),
          host_name: emptyToNull(first?.host_name),
        },
      }, { params: authParams() });
      message.success(t('hosts_merged'));
      setSuggestionOpen(false);
      window.location.reload();
    } catch (err: any) {
      message.error(err?.response?.data?.error || t('merge_failed'));
    } finally {
      setBusy(false);
    }
  };

  const startMerge = () => {
    if (selectedHostIds.length < 2) {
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
        ids: selectedHostIds,
        merged: {
          alias: mergeValues.alias,
          host_name: emptyToNull(mergeValues.host_name),
          ssh_user: emptyToNull(mergeValues.ssh_user),
          ssh_port: Number(mergeValues.ssh_port || 22),
          identity_file: emptyToNull(mergeValues.identity_file),
          proxy_jump: emptyToNull(mergeValues.proxy_jump),
        },
      }, { params: authParams() });
      message.success(t('hosts_merged'));
      setMergeOpen(false);
      window.location.reload();
    } catch (err: any) {
      message.error(err?.response?.data?.error || t('merge_failed'));
    } finally {
      setBusy(false);
    }
  };

  const probe = async () => {
    setBusy(true);
    try {
      const res = await axios.post('/api/ssh-hosts/probe', { ids: selectedHostIds.length ? selectedHostIds : undefined }, { params: authParams() });
      pollProbe(res.data.job_id);
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'Probe failed.');
      setBusy(false);
    }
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
      const res = await axios.post('/api/ssh-hosts/import-reachable', { ids: selectedHostIds.length ? selectedHostIds : undefined }, { params: authParams() });
      pollImport(res.data.job_id);
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'Nested import failed.');
      setBusy(false);
    }
  };

  const archiveSelected = async (archived: boolean) => {
    if (!selectedHostIds.length) {
      message.warning(t('select_hosts_first'));
      return;
    }
    setBusy(true);
    try {
      await axios.post('/api/ssh-hosts/archive', { ids: selectedHostIds, archived }, { params: authParams() });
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
          <Button onClick={startMerge} disabled={selectedHostIds.length < 2}>{t('merge')}</Button>
          <Button loading={busy} disabled={!selectedHostIds.length} onClick={() => archiveSelected(true)}>{t('archive')}</Button>
          <Button loading={busy} disabled={!selectedHostIds.length} onClick={() => archiveSelected(false)}>{t('unarchive')}</Button>
          <Button loading={busy} onClick={probe}>{t('probe_login')}</Button>
          <Button loading={busy} onClick={importReachable}>{t('import_from_reachable')}</Button>
        </Space>
      </Card>
      {!!groups.length && (
        <Card title={t('grouping_suggestions')} className="soft-card">
          <Space wrap>
            {groups.slice(0, 20).map((group) => (
              <Button key={group.key} size="small" type={groupFilter?.key === group.key ? 'primary' : 'default'} onClick={() => reviewSuggestion(group)}>
                {group.label} ({group.host_ids.length})
              </Button>
            ))}
            {groupFilter && <Button size="small" onClick={clearGroupFilter}>{t('clear_group_filter')}</Button>}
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
          pagination={{ defaultPageSize: 20, showSizeChanger: true, pageSizeOptions: [10, 20, 50, 100], showTotal: (total) => `${total} ${t('hosts')}` }}
          columns={[
            { title: t('hostname'), render: (_: unknown, row: any) => primaryAlias(row) },
            { title: t('host'), dataIndex: 'host_name', render: (v, row) => v || primaryAlias(row) },
            { title: t('subnet'), render: (_: unknown, row: any) => subnetKeys(row.host_name || primaryAlias(row))[0] },
            { title: t('user'), render: (_: unknown, row: any) => <AliasTagList aliases={row.profile_users} /> },
            { title: t('port'), render: (_: unknown, row: any) => <AliasTagList aliases={row.profile_ports} /> },
            { title: t('configs_count'), render: (_: unknown, row: any) => row.profiles?.length || 1 },
            { title: t('tags'), dataIndex: 'tags', render: (tags?: string[]) => <TagList tags={tags} /> },
            { title: t('alias'), dataIndex: 'aliases', render: (aliases?: string[]) => <AliasTagList aliases={aliases} /> },
            { title: t('notes'), dataIndex: 'notes', ellipsis: true },
          ]}
          expandable={{
            expandedRowRender: (row) => (
              <Table
                size="small"
                pagination={false}
                rowKey="id"
                dataSource={row.profiles || []}
                columns={[
                  { title: t('alias'), dataIndex: 'aliases', render: (aliases?: string[]) => <AliasTagList aliases={aliases} /> },
                  { title: t('host'), dataIndex: 'host_name', render: (v) => v || '-' },
                  { title: t('user'), dataIndex: 'user', render: (v) => v || '-' },
                  { title: t('port'), dataIndex: 'port', render: (v) => v || 22 },
                  { title: t('private_path'), dataIndex: 'identity', ellipsis: true, render: (v) => v || '-' },
                  { title: 'ProxyJump', dataIndex: 'proxy_jump', ellipsis: true, render: (v) => v || '-' },
                  { title: t('source'), dataIndex: 'source', render: (v) => v || '-' },
                ]}
              />
            ),
            rowExpandable: (row) => (row.profiles?.length || 0) > 1,
          }}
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
      <Modal
        title={t('merge_suggestion_review')}
        open={suggestionOpen}
        onCancel={() => setSuggestionOpen(false)}
        onOk={approveSuggestionMerge}
        okText={t('approve_merge')}
        cancelText={t('cancel')}
        confirmLoading={busy}
        okButtonProps={{ disabled: suggestionHostIds.length < 2 }}
        width={860}
      >
        <Space direction="vertical" size="middle" style={{ width: '100%' }}>
          <Alert
            type="info"
            showIcon
            message={activeSuggestion?.label || t('grouping_suggestions')}
            description={t('merge_suggestion_review_desc')}
          />
          <Space wrap>
            <Tag color="blue">{t('configs_count')}: {suggestionHostIds.length}</Tag>
            <Tag color="green">{t('hosts')}: {suggestionRows.length}</Tag>
          </Space>
          <Table
            size="small"
            pagination={false}
            rowKey="id"
            dataSource={suggestionProfiles}
            columns={[
              { title: t('alias'), dataIndex: 'aliases', render: (aliases?: string[]) => <AliasTagList aliases={aliases} /> },
              { title: t('host'), dataIndex: 'host_name', render: (v) => v || '-' },
              { title: t('user'), dataIndex: 'user', render: (v) => v || '-' },
              { title: t('port'), dataIndex: 'port', render: (v) => v || 22 },
              { title: t('private_path'), dataIndex: 'identity', ellipsis: true, render: (v) => v || '-' },
              { title: 'ProxyJump', dataIndex: 'proxy_jump', ellipsis: true, render: (v) => v || '-' },
              { title: t('source'), dataIndex: 'source', render: (v) => v || '-' },
            ]}
          />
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
  const { user, authParams } = useAuth();
  const [selected, setSelected] = useState<React.Key[]>([]);
  const { busy, setBusy, probeJob, pollProbe } = usePersistentSshProbeJob(user?.email, authParams);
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
  const selectedHostIds = rows
    .filter((row) => selected.includes(routerRowKey(row)))
    .map(routerHostId)
    .filter(Boolean);

  const probe = async () => {
    if (!selectedHostIds.length) {
      message.warning(t('select_hosts_first'));
      return;
    }
    setBusy(true);
    try {
      const res = await axios.post('/api/ssh-hosts/probe', { ids: selectedHostIds }, { params: authParams() });
      pollProbe(res.data.job_id);
    } catch (err: any) {
      message.error(err?.response?.data?.error || 'Probe failed.');
      setBusy(false);
    }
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
          <Button loading={busy} disabled={!selectedHostIds.length} onClick={probe}>{t('probe_login')}</Button>
        </Space>
      </Card>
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
      <Card className="soft-card table-card">
        <Table
          size="small"
          rowKey={routerRowKey}
          rowSelection={{ selectedRowKeys: selected, onChange: setSelected }}
          dataSource={filtered}
          pagination={{ defaultPageSize: 20, showSizeChanger: true, pageSizeOptions: [10, 20, 50, 100], showTotal: (total) => `${total} ${t('routers')}` }}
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
  const [preview, setPreview] = useState('');
  const [previewLoading, setPreviewLoading] = useState(false);
  const [replaceBusy, setReplaceBusy] = useState(false);
  const issueGroups = useMemo(() => {
    const grouped = new Map<string, { code: string; severity: string; items: Array<{ issue: ValidationIssue; index: number }> }>();
    issues.forEach((issue, index) => {
      const existing = grouped.get(issue.code) || { code: issue.code, severity: issue.severity, items: [] };
      existing.items.push({ issue, index });
      if (issue.severity === 'error') {
        existing.severity = 'error';
      }
      grouped.set(issue.code, existing);
    });
    return Array.from(grouped.values()).sort((a, b) => {
      if (a.severity !== b.severity) return a.severity === 'error' ? -1 : 1;
      return a.code.localeCompare(b.code);
    });
  }, [issues]);

  const runSelectedIssueAction = async (selected?: string) => {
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
      window.history.pushState({}, '', '/settings');
      window.location.reload();
    } else {
      message.info(t('issue_action_recorded'));
    }
  };

  const runIssueAction = async (issue: ValidationIssue, index: number) => {
    const selected = actions[`${issue.code}-${index}`] || issueActionOptions(issue.code, t)[0]?.value;
    await runSelectedIssueAction(selected);
  };

  const runIssueGroupAction = async (code: string) => {
    const selected = actions[`group:${code}`] || issueActionOptions(code, t)[0]?.value;
    await runSelectedIssueAction(selected);
  };

  const loadPreview = async () => {
    setPreviewLoading(true);
    try {
      const res = await axios.get('/api/config/preview', { params: authParams() });
      setPreview(res.data.config || '');
    } catch (err: any) {
      message.error(err?.response?.data?.error || t('preview_failed'));
    } finally {
      setPreviewLoading(false);
    }
  };

  const applyPreview = () => {
    Modal.confirm({
      title: t('replace_ssh_config'),
      content: t('replace_preview_config_desc'),
      okText: t('replace'),
      cancelText: t('cancel'),
      onOk: async () => {
        setReplaceBusy(true);
        try {
          await axios.post('/api/config/apply', null, { params: authParams() });
          message.success(t('ssh_config_replaced'));
        } catch (err: any) {
          message.error(err?.response?.data?.error || t('replace_failed'));
        } finally {
          setReplaceBusy(false);
        }
      },
    });
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      <Title level={2}>{t('validation')}</Title>
      {issues.length === 0 ? (
        <Alert type="success" showIcon message={t('inventory_valid')} />
      ) : (
        <div className="issue-list">
          {issueGroups.map((group) => (
            <Card
              key={group.code}
              className="soft-card"
              title={(
                <Space wrap>
                  <Tag color={group.severity === 'error' ? 'red' : 'orange'}>
                    {t('issue_group_count', { count: group.items.length })}
                  </Tag>
                  <Text strong>{group.code}</Text>
                </Space>
              )}
            >
              <Space direction="vertical" size="middle" style={{ width: '100%' }}>
                <Alert
                  type={group.severity === 'error' ? 'error' : 'warning'}
                  showIcon
                  message={issueSuggestion(group.code, t)}
                />
                <Space wrap>
                  <Select
                    value={actions[`group:${group.code}`] || issueActionOptions(group.code, t)[0]?.value}
                    onChange={(value) => setActions((prev) => ({ ...prev, [`group:${group.code}`]: value }))}
                    options={issueActionOptions(group.code, t)}
                    style={{ minWidth: 260 }}
                  />
                  <Button size="small" type="primary" onClick={() => runIssueGroupAction(group.code)}>
                    {t('run_action_for_group')}
                  </Button>
                </Space>
                <List
                  size="small"
                  dataSource={group.items}
                  renderItem={({ issue, index }) => (
                    <List.Item
                      actions={[
                        <Select
                          key="action"
                          size="small"
                          value={actions[`${issue.code}-${index}`] || issueActionOptions(issue.code, t)[0]?.value}
                          onChange={(value) => setActions((prev) => ({ ...prev, [`${issue.code}-${index}`]: value }))}
                          options={issueActionOptions(issue.code, t)}
                          style={{ minWidth: 220 }}
                        />,
                        <Button key="run" size="small" onClick={() => runIssueAction(issue, index)}>{t('run_action')}</Button>,
                      ]}
                    >
                      <List.Item.Meta
                        title={issue.message}
                        description={<Text type="secondary">{issue.code}</Text>}
                      />
                    </List.Item>
                  )}
                />
              </Space>
            </Card>
          ))}
        </div>
      )}
      <Card className="soft-card" title={t('validation_config_preview')}>
        <Space direction="vertical" size="middle" style={{ width: '100%' }}>
          <Text type="secondary">{t('validation_config_preview_desc')}</Text>
          <Space wrap>
            <Button loading={previewLoading} onClick={loadPreview}>{t('preview_ssh_config')}</Button>
            <Button type="primary" loading={replaceBusy} disabled={!preview.trim()} onClick={applyPreview}>{t('replace_with_preview')}</Button>
          </Space>
          <pre className="config-preview compact-preview">{preview || t('preview_ssh_config_empty')}</pre>
        </Space>
      </Card>
    </Space>
  );
}

function SettingsView({
  settings,
  onRunBackup,
  email,
  isAdmin,
  config,
  diff,
  inventory,
  networkReport,
}: {
  settings: Settings | null;
  onRunBackup: () => void;
  email: string;
  isAdmin: boolean;
  config: string;
  diff: string;
  inventory: Inventory;
  networkReport: NetworkReport;
}) {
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
      <Tabs
        items={[
          {
            key: 'general',
            label: t('app_settings'),
            children: <Row gutter={[16, 16]}>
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
            </Row>,
          },
          {
            key: 'ssh',
            label: t('ssh_config'),
            children: <ConfigView config={config} diff={diff} />,
          },
          {
            key: 'vpn',
            label: t('vpn_profiles'),
            children: (
              <Space direction="vertical" size="middle" style={{ width: '100%' }}>
                <GenericTable rows={inventory.vpn_profiles} />
                <NetworkVpnView rows={networkReport.vpns || []} />
              </Space>
            ),
          },
        ]}
      />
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
      {tags.filter((tag) => !tag.startsWith('machine-id:') && !tag.startsWith('alias:') && !tag.startsWith('hostname:')).map((tag) => (
        <Tag color={tagColor(tag)} key={tag}>{displayTag(tag, t)}</Tag>
      ))}
    </>
  );
}

function AliasTagList({ aliases }: { aliases?: string[] }) {
  if (!aliases?.length) return <Text type="secondary">-</Text>;
  return (
    <Space wrap size={4}>
      {aliases.map((alias) => <Tag key={alias}>{alias}</Tag>)}
    </Space>
  );
}

function groupSshHostRows(rows: Array<Record<string, any>>) {
  const groups = new Map<string, any>();
  const usersByHostname = new Map<string, Set<string>>();
  for (const row of rows) {
    const hostname = probedHostnameForRow(row);
    const user = row.users?.[0]?.user;
    if (hostname && user) {
      const users = usersByHostname.get(hostname) || new Set<string>();
      users.add(user);
      usersByHostname.set(hostname, users);
    }
  }

  for (const row of rows) {
    const machineId = (row.tags || []).find((tag: string) => tag.startsWith('machine-id:'))?.slice('machine-id:'.length) || '';
    const probedHostname = probedHostnameForRow(row);
    const hostname = probedHostname || primaryAlias(row);
    const key = machineId ? `machine:${machineId}` : probedHostname ? `hostname:${probedHostname.toLowerCase()}` : `entry:${row.name}`;
    const aliases = Array.from(new Set([
      ...(row.aliases || []),
      ...(row.tags || []).filter((tag: string) => tag.startsWith('alias:')).map((tag: string) => tag.slice('alias:'.length)),
    ].filter(Boolean)));
    const profileAliases = aliasesForProfile(row, aliases, usersByHostname);
    const profile = sshProfileForRow(row, profileAliases);
    const displayAliases = profileAliases.includes(hostname) ? profileAliases : [hostname, ...profileAliases];
    const existing = groups.get(key);
    if (!existing) {
      groups.set(key, {
        ...row,
        aliases: displayAliases,
        host_name: row.host_name,
        profile_users: uniqueValues([profile.user].filter(Boolean)),
        profile_ports: uniqueValues([String(profile.port || 22)]),
        profiles: [profile],
        host_ids: [row.name],
      });
      continue;
    }
    existing.host_ids.push(row.name);
    existing.aliases = Array.from(new Set([...(existing.aliases || []), ...displayAliases]));
    existing.tags = Array.from(new Set([...(existing.tags || []), ...(row.tags || [])]));
    existing.profile_users = uniqueValues([...(existing.profile_users || []), profile.user].filter(Boolean));
    existing.profile_ports = uniqueValues([...(existing.profile_ports || []), String(profile.port || 22)]);
    existing.profiles = [...(existing.profiles || []), profile];
    existing.notes = [existing.notes, row.notes].filter(Boolean).join('\n');
  }
  return Array.from(groups.values());
}

function primaryAlias(row: any) {
  const probedHostname = probedHostnameForRow(row);
  if (probedHostname) return probedHostname;
  return row.aliases?.[0] || row.name || '-';
}

function probedHostnameForRow(row: any) {
  return (row.tags || []).find((tag: string) => tag.startsWith('hostname:'))?.slice('hostname:'.length);
}

function aliasesForProfile(row: any, aliases: string[], usersByHostname: Map<string, Set<string>>) {
  const hostname = probedHostnameForRow(row);
  const user = row.users?.[0]?.user;
  const profileAliases = [...aliases];
  if (hostname && user && (usersByHostname.get(hostname)?.size || 0) > 1) {
    profileAliases.unshift(`${user}@${hostname}`);
  }
  return uniqueValues(profileAliases);
}

function sshProfileForRow(row: any, aliases: string[]) {
  return {
    id: row.name,
    aliases,
    host_name: row.host_name,
    user: row.users?.[0]?.user,
    port: row.port || 22,
    identity: row.identity,
    proxy_jump: row.proxy_jump,
    source: (row.tags || []).find((tag: string) => tag.startsWith('source:'))?.slice('source:'.length) || row.network,
  };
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

function routerHostId(row: any) {
  const tag = (row.tags || []).find((item: string) => item.startsWith('host-id:'));
  return tag ? tag.slice('host-id:'.length) : null;
}

function routerRowKey(row: any) {
  return routerHostId(row) || row.name || routerHost(row);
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
  if (source === 'bridge-fdb') return 'cyan';
  if (source === 'bridge-vlan') return 'gold';
  if (source === 'lldp') return 'purple';
  if (source === 'switch') return 'magenta';
  return 'default';
}

function displayClientSource(source: string, t: (key: string, options?: any) => string) {
  const key = `client_source_${source.replaceAll('-', '_')}`;
  const translated = t(key);
  return translated === key ? source : translated;
}

function reportStatusColor(status: string) {
  if (status === 'closed' || status === 'handled') return 'green';
  if (status === 'read') return 'blue';
  return 'orange';
}

function displayReportStatus(status: string, t: (key: string, options?: any) => string) {
  const key = `report_status_${status}`;
  const translated = t(key);
  return translated === key ? status : translated;
}

function graphEdgeClass(kind?: string) {
  if (kind === 'wifi') return 'wireless-edge';
  if (kind === 'vpn') return 'tunnel-edge';
  if (kind === 'pppoe') return 'wan-edge';
  return 'coax-edge';
}

function groupOpenVpnRows(rows: Array<Record<string, any>>) {
  const groups = new Map<string, any>();
  for (const row of rows) {
    const key = openVpnGroupKey(row);
    const existing = groups.get(key);
    if (!existing) {
      groups.set(key, {
        group_key: key,
        service_name: openVpnServiceName(row),
        mode: row.mode || 'unknown',
        status: row.status || 'unknown',
        enabled: row.enabled || '-',
        proto: row.proto || '-',
        dev: row.dev || '-',
        remote: row.remote || '-',
        local_port: row.local_port || '-',
        tunnel_network: row.tunnel_network || '-',
        routes: uniqueValues(row.routes || []),
        hosts: uniqueValues([row.host_alias].filter(Boolean)),
        configs_count: 1,
        instances: [row],
      });
      continue;
    }
    existing.instances.push(row);
    existing.hosts = uniqueValues([...existing.hosts, row.host_alias].filter(Boolean));
    existing.configs_count = existing.instances.length;
    existing.status = bestOpenVpnStatus([...existing.instances.map((item: any) => item.status)]);
    existing.enabled = summarizeOpenVpnEnabled(existing.instances);
    existing.proto = summarizeValues(existing.instances.map((item: any) => item.proto));
    existing.dev = summarizeValues(existing.instances.map((item: any) => item.dev));
    existing.remote = summarizeValues(existing.instances.map((item: any) => item.remote));
    existing.local_port = summarizeValues(existing.instances.map((item: any) => item.local_port));
    existing.tunnel_network = summarizeValues(existing.instances.map((item: any) => item.tunnel_network));
    existing.routes = uniqueValues(existing.instances.flatMap((item: any) => item.routes || []));
  }
  return Array.from(groups.values()).sort((a, b) => {
    if (a.mode !== b.mode) return String(a.mode).localeCompare(String(b.mode));
    return String(a.service_name).localeCompare(String(b.service_name));
  });
}

function openVpnGroupKey(row: Record<string, any>) {
  const mode = normalizeGroupValue(row.mode);
  const proto = normalizeGroupValue(row.proto);
  const dev = normalizeGroupValue(row.dev);
  if (mode === 'server') {
    return [
      'server',
      normalizeGroupValue(row.local_port || '1194'),
      normalizeNetworkToken(row.tunnel_network),
      dev,
      proto,
    ].join('|');
  }
  return [
    mode,
    normalizeGroupValue(row.remote),
    normalizeNetworkToken(row.tunnel_network),
    dev,
    proto,
  ].join('|');
}

function openVpnServiceName(row: Record<string, any>) {
  const mode = row.mode || 'unknown';
  if (mode === 'server') {
    return `OpenVPN server ${row.local_port || '1194'} ${row.tunnel_network || row.dev || ''}`.trim();
  }
  return `OpenVPN client ${row.remote || row.tunnel_network || row.dev || row.host_alias || ''}`.trim();
}

function normalizeGroupValue(value: unknown) {
  return String(value || 'unknown').trim().toLowerCase();
}

function normalizeNetworkToken(value: unknown) {
  const text = normalizeGroupValue(value);
  return text.replace(/\s+/g, ' ');
}

function uniqueValues(values: unknown[]) {
  return Array.from(new Set(values.map((value) => String(value || '').trim()).filter(Boolean)));
}

function summarizeValues(values: unknown[]) {
  const unique = uniqueValues(values);
  if (!unique.length) return '-';
  if (unique.length === 1) return unique[0];
  return unique.join(', ');
}

function bestOpenVpnStatus(statuses: unknown[]) {
  const unique = uniqueValues(statuses);
  if (unique.includes('running')) return 'running';
  if (unique.includes('detected')) return 'detected';
  return unique[0] || 'unknown';
}

function summarizeOpenVpnEnabled(rows: Array<Record<string, any>>) {
  const enabledCount = rows.filter(isOpenVpnEnabled).length;
  if (enabledCount === rows.length) return '1';
  if (enabledCount === 0) return '0';
  return `${enabledCount}/${rows.length}`;
}

function isHiddenInfrastructureNetwork(network: Record<string, any>) {
  const cidr = String(network.network_cidr || '').toLowerCase();
  if (cidr === '127.0.0.0/8' || cidr === '::1/128' || cidr === 'localhost') return true;
  if (cidr.startsWith('172.17.') || cidr.startsWith('172.18.') || cidr.startsWith('172.19.')) return true;
  if (cidr.startsWith('169.254.')) return true;
  return (network.hosts || []).some((host: any) => isHiddenInfrastructureInterface(host.interface_name));
}

function isHiddenInfrastructureRoute(route: Record<string, any>, hiddenHostIds: Set<string>) {
  if (hiddenHostIds.has(route.host_entry_id)) return true;
  return isHiddenInfrastructureInterface(route.interface_name);
}

function isHiddenInfrastructureInterface(interfaceName?: string) {
  const name = String(interfaceName || '').toLowerCase();
  return (
    name === 'lo' ||
    name.startsWith('docker') ||
    name.startsWith('br-') ||
    name.startsWith('veth') ||
    name.startsWith('virbr') ||
    name.startsWith('podman') ||
    name.startsWith('cni') ||
    name.includes('container')
  );
}

function isOpenVpnEnabled(row: Record<string, any>) {
  const enabled = String(row.enabled ?? '').trim().toLowerCase();
  if (['1', 'true', 'yes', 'on', 'enabled'].includes(enabled)) return true;
  if (['0', 'false', 'no', 'off', 'disabled'].includes(enabled)) return false;

  const status = String(row.status ?? '').trim().toLowerCase();
  return ['running', 'detected', 'active'].includes(status);
}

function optionsWithCounts(rows: Array<Record<string, any>>, getValue: (row: Record<string, any>) => string) {
  const counts = new Map<string, number>();
  for (const row of rows) {
    const value = getValue(row).trim() || 'unknown';
    counts.set(value, (counts.get(value) || 0) + 1);
  }
  return Array.from(counts.entries())
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([value, count]) => ({ value, label: `${value} (${count})` }));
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
