import React, { useEffect, useMemo, useState } from 'react';
import {
  Alert,
  Badge,
  Button,
  Card,
  Col,
  ConfigProvider,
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
  PartitionOutlined,
  ReloadOutlined,
  SafetyCertificateOutlined,
} from '@ant-design/icons';
import axios from 'axios';

const { Header, Content, Footer } = Layout;
const { Title, Paragraph, Text } = Typography;

type ValidationIssue = {
  severity: string;
  code: string;
  message: string;
};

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

const emptyInventory: Inventory = {
  networks: [],
  routers: [],
  hosts: [],
  identities: [],
  vpn_profiles: [],
  trust_relationships: [],
};

const App: React.FC = () => {
  const [active, setActive] = useState('dashboard');
  const [inventory, setInventory] = useState<Inventory>(emptyInventory);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [config, setConfig] = useState('');
  const [diff, setDiff] = useState('');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');

  const load = async () => {
    setLoading(true);
    setError('');
    try {
      const [inventoryRes, summaryRes, previewRes, diffRes] = await Promise.all([
        axios.get('/api/inventory'),
        axios.get('/api/summary'),
        axios.get('/api/config/preview'),
        axios.get('/api/config/diff'),
      ]);
      setInventory(inventoryRes.data);
      setSummary(summaryRes.data);
      setConfig(previewRes.data.config || '');
      setDiff(diffRes.data.diff || '');
    } catch (err: any) {
      setInventory(emptyInventory);
      setSummary(null);
      setConfig('');
      setDiff('');
      setError(err?.response?.data?.error || 'Inventory not initialized.');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    document.title = 'Netward Manager | 網境管家';
    load();
  }, []);

  const initInventory = async () => {
    try {
      await axios.post('/api/init');
      message.success('Inventory initialized.');
      load();
    } catch {
      message.error('Failed to initialize inventory.');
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
            items={[
              { key: 'dashboard', icon: <DashboardOutlined />, label: 'Dashboard' },
              { key: 'inventory', icon: <PartitionOutlined />, label: 'Inventory' },
              { key: 'config', icon: <CodeOutlined />, label: 'SSH Config' },
              { key: 'validation', icon: <CheckCircleOutlined />, label: 'Validation' },
            ]}
          />
          <Button icon={<ReloadOutlined />} loading={loading} onClick={load} />
        </Header>
        <Content className="content">
          {error && (
            <Alert
              type="warning"
              showIcon
              message="Inventory needs initialization"
              description={error}
              action={<Button type="primary" onClick={initInventory}>Initialize</Button>}
              style={{ marginBottom: 18 }}
            />
          )}
          {active === 'dashboard' && (
            <Dashboard
              metrics={metricCards}
              issues={issues}
              errorCount={errorCount}
              warningCount={warningCount}
              inventory={inventory}
            />
          )}
          {active === 'inventory' && <InventoryView inventory={inventory} />}
          {active === 'config' && <ConfigView config={config} diff={diff} />}
          {active === 'validation' && <ValidationView issues={issues} />}
        </Content>
        <Footer style={{ textAlign: 'center', background: 'transparent' }}>
          Netward Manager / 網境管家 · local-first SSH, VPN and OpenWrt inventory
        </Footer>
      </Layout>
    </ConfigProvider>
  );
};

function Dashboard({
  metrics,
  issues,
  errorCount,
  warningCount,
  inventory,
}: {
  metrics: Array<{ title: string; value: number; icon: React.ReactNode }>;
  issues: ValidationIssue[];
  errorCount: number;
  warningCount: number;
  inventory: Inventory;
}) {
  return (
    <>
      <div className="page-title">
        <Title level={2}>網境管家</Title>
        <Paragraph type="secondary">
          Central inventory for routers, VPN profiles, SSH hosts, identities, and trust relationships.
        </Paragraph>
      </div>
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
              <Text type="secondary">Remote changes are intentionally excluded from the MVP; generated config is previewable before apply.</Text>
            </Space>
          </Card>
        </Col>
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
            <Alert
              key={`${issue.code}-${index}`}
              type={issue.severity === 'error' ? 'error' : 'warning'}
              showIcon
              message={`${issue.code}: ${issue.message}`}
            />
          ))}
        </div>
      )}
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
