import { useEffect, useMemo, useState } from 'react';
import { Alert, Button, Card, Checkbox, Col, Descriptions, Input, Row, Select, Space, Tag, Typography, message } from 'antd';
import { DownloadOutlined, ReloadOutlined } from '@ant-design/icons';
import axios from 'axios';
import { useTranslation } from 'react-i18next';
import { useAuth } from '../AuthContext';
import { TopologyGraph } from '../components/topology/TopologyGraph';
import type { TopologyEdge, TopologyNode, TopologyResponse } from '../types/topology';

const { Title, Paragraph, Text } = Typography;

const NODE_FILTERS = [
  { value: 'router', labelKey: 'show_routers' },
  { value: 'host', labelKey: 'show_hosts' },
  { value: 'network', labelKey: 'show_networks' },
  { value: 'subnet', labelKey: 'show_subnets' },
  { value: 'vpn', labelKey: 'show_vpn_nodes' },
  { value: 'ssh_key', labelKey: 'show_ssh_keys' },
];

const EDGE_FILTERS = [
  { value: 'lan', labelKey: 'show_lan_links' },
  { value: 'gateway', labelKey: 'show_gateways' },
  { value: 'vpn', labelKey: 'show_vpn_links' },
  { value: 'trust', labelKey: 'show_ssh_trust' },
  { value: 'proxy_jump', labelKey: 'show_proxy_jump' },
  { value: 'route', labelKey: 'show_routes' },
  { value: 'ssh', labelKey: 'show_ssh_links' },
];

const DEFAULT_NODE_TYPES = ['router', 'subnet'];
const DEFAULT_EDGE_TYPES = ['gateway', 'vpn'];

export function TopologyPage({ embedded = false }: { embedded?: boolean }) {
  const { t } = useTranslation();
  const { authParams } = useAuth();
  const [topology, setTopology] = useState<TopologyResponse>({ nodes: [], edges: [] });
  const [selectedNodeTypes, setSelectedNodeTypes] = useState<string[]>(DEFAULT_NODE_TYPES);
  const [selectedEdgeTypes, setSelectedEdgeTypes] = useState<string[]>(DEFAULT_EDGE_TYPES);
  const [layoutName, setLayoutName] = useState<'breadthfirst' | 'cose' | 'circle' | 'grid'>('cose');
  const [search, setSearch] = useState('');
  const [selected, setSelected] = useState<{ kind: 'node'; value: TopologyNode } | { kind: 'edge'; value: TopologyEdge } | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');

  const loadTopology = async () => {
    setLoading(true);
    setError('');
    try {
      const res = await axios.get('/api/topology', { params: authParams() });
      setTopology(res.data || { nodes: [], edges: [] });
    } catch (err: any) {
      setError(err?.response?.data?.error || t('topology_load_failed'));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadTopology();
  }, []);

  const counts = useMemo(() => ({
    nodes: topology.nodes.length,
    edges: topology.edges.length,
    routers: topology.nodes.filter((node) => node.type === 'router').length,
    hosts: topology.nodes.filter((node) => node.type === 'host').length,
  }), [topology]);

  const exportPlantUml = async () => {
    try {
      const res = await axios.get('/api/topology/export/plantuml', { params: authParams(), responseType: 'text' });
      await navigator.clipboard.writeText(res.data);
      message.success(t('plantuml_copied'));
    } catch (err: any) {
      message.error(err?.response?.data?.error || t('plantuml_export_failed'));
    }
  };

  return (
    <Space direction="vertical" size="middle" style={{ width: '100%' }}>
      {!embedded && (
        <div className="page-title">
          <Title level={2}>{t('network_topology')}</Title>
          <Paragraph type="secondary">{t('topology_page_desc')}</Paragraph>
        </div>
      )}
      {error && <Alert type="warning" showIcon message={t('topology_load_failed')} description={error} />}
      <Card className="soft-card topology-controls">
        <Space wrap>
          <Input.Search
            allowClear
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder={t('search_topology')}
            style={{ width: 280 }}
          />
          <Select
            value={layoutName}
            onChange={setLayoutName}
            options={[
              { value: 'cose', label: 'cose' },
              { value: 'breadthfirst', label: 'breadthfirst' },
              { value: 'circle', label: 'circle' },
              { value: 'grid', label: 'grid' },
            ]}
            style={{ width: 150 }}
          />
          <Button icon={<ReloadOutlined />} loading={loading} onClick={loadTopology}>{t('refresh')}</Button>
          <Button icon={<DownloadOutlined />} onClick={exportPlantUml}>{t('export_plantuml')}</Button>
          <Tag color="blue">{`${counts.nodes} ${t('nodes')}`}</Tag>
          <Tag color="green">{`${counts.edges} ${t('edges')}`}</Tag>
          <Tag>{`${counts.routers} ${t('routers')}`}</Tag>
          <Tag>{`${counts.hosts} ${t('hosts')}`}</Tag>
          <Text type="secondary">{t('topology_router_view_hint')}</Text>
        </Space>
        <div className="topology-filter-row">
          <Text type="secondary">{t('node_filters')}</Text>
          <Checkbox.Group value={selectedNodeTypes} onChange={(values) => setSelectedNodeTypes(values.map(String))}>
            <Space wrap>
              {NODE_FILTERS.map((item) => (
                <Checkbox key={item.value} value={item.value}>{t(item.labelKey)}</Checkbox>
              ))}
            </Space>
          </Checkbox.Group>
          <div className="topology-filter-group">
            <Text type="secondary">{t('edge_filters')}</Text>
            <Checkbox.Group value={selectedEdgeTypes} onChange={(values) => setSelectedEdgeTypes(values.map(String))}>
              <Space wrap>
                {EDGE_FILTERS.map((item) => (
                  <Checkbox key={item.value} value={item.value}>{t(item.labelKey)}</Checkbox>
                ))}
              </Space>
            </Checkbox.Group>
          </div>
        </div>
      </Card>
      <Row gutter={[16, 16]}>
        <Col xs={24} xl={18}>
          <Card className="soft-card topology-card" bodyStyle={{ padding: 0 }}>
            <TopologyGraph
              nodes={topology.nodes}
              edges={topology.edges}
              selectedNodeTypes={selectedNodeTypes}
              selectedEdgeTypes={selectedEdgeTypes}
              layoutName={layoutName}
              searchQuery={search}
              onSelectNode={(node) => setSelected({ kind: 'node', value: node })}
              onSelectEdge={(edge) => setSelected({ kind: 'edge', value: edge })}
            />
          </Card>
        </Col>
        <Col xs={24} xl={6}>
          <TopologyDetails selected={selected} />
        </Col>
      </Row>
    </Space>
  );
}

function TopologyDetails({ selected }: { selected: { kind: 'node'; value: TopologyNode } | { kind: 'edge'; value: TopologyEdge } | null }) {
  const { t } = useTranslation();
  if (!selected) {
    return (
      <Card className="soft-card" title={t('details')}>
        <Text type="secondary">{t('select_topology_item')}</Text>
      </Card>
    );
  }
  const value = selected.value;
  const metadata = value.metadata || {};
  return (
    <Card className="soft-card topology-detail-panel" title={selected.kind === 'node' ? t('node_details') : t('edge_details')}>
      <Descriptions size="small" column={1} bordered>
        <Descriptions.Item label="ID">{value.id}</Descriptions.Item>
        <Descriptions.Item label={t('type')}>{value.type}</Descriptions.Item>
        {'label' in value && <Descriptions.Item label={t('name')}>{value.label || '-'}</Descriptions.Item>}
        {'status' in value && <Descriptions.Item label={t('status')}>{value.status || 'unknown'}</Descriptions.Item>}
        {'source' in value && <Descriptions.Item label={t('source')}>{value.source}</Descriptions.Item>}
        {'target' in value && <Descriptions.Item label="Target">{value.target}</Descriptions.Item>}
      </Descriptions>
      <div className="metadata-list">
        {Object.entries(metadata).map(([key, item]) => (
          <div className="metadata-row" key={key}>
            <Text type="secondary">{key}</Text>
            <Text>{formatMetadata(item)}</Text>
          </div>
        ))}
        {!Object.keys(metadata).length && <Text type="secondary">-</Text>}
      </div>
    </Card>
  );
}

function formatMetadata(value: unknown): string {
  if (value === null || value === undefined || value === '') return '-';
  if (Array.isArray(value)) return value.length ? value.map((item) => formatMetadata(item)).join(', ') : '-';
  if (typeof value === 'object') return JSON.stringify(value);
  return String(value);
}
