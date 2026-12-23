import { Alert, Card, Descriptions, Empty, Input, Select, Space, Table, Tag, Typography } from 'antd';
import axios from 'axios';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { IngressProposals } from './IngressProposals';

type Health = 'healthy' | 'unhealthy' | 'unknown' | 'not-configured';
type Receipt = { source: string; state: string; observed_at: string; revision?: string; reference?: string };
type Route = {
  id: string;
  host: string;
  network: string;
  port: 80 | 443;
  dns: string;
  edge: string;
  sni: string;
  method: string;
  path: string;
  backend: string;
  owner: string;
  health: Health;
  source: string;
  confidence: string;
  last_verified: string | null;
  tls_expiry: string | null;
  observations: Receipt[];
};
type Snapshot = { id: string; at: string; rows: Route[] };
type Inventory = { configured: boolean; snapshots: Snapshot[] };
type Change = { id: string; kind: 'added' | 'removed' | 'changed'; fields: string[] };

const captions = {
  en: {
    title: 'HTTP / HTTPS ingress', error: 'Unable to load ingress receipts.', unconfigured: 'No ingress receipt source configured.',
    empty: 'No ingress receipts available.', search: 'Search domain, backend, or source', status: 'All health states',
    version: 'Receipt version', compare: 'Compare with an earlier version', route: 'Route details', host: 'Domain',
    network: 'Network', rule: 'HTTP rule', health: 'Health', alerts: 'Alerts', dns: 'DNS', edge: 'Edge', backend: 'Backend',
    owner: 'Owner', source: 'Evidence', verified: 'Last verified', until: 'TLS expiration', changes: 'Snapshot differences',
    noChanges: 'No route changes', diffError: 'Unable to compare snapshots.', wildcard: 'Wildcard rule',
    stale: 'Stale evidence', expired: 'Certificate expired', expiring: 'Certificate expires soon', conflict: 'Review competing routes',
    healthy: 'Healthy', unhealthy: 'Unhealthy', unknown: 'Unknown', 'not-configured': 'Not configured',
    added: 'Added', removed: 'Removed', changed: 'Changed',
  },
  zh: {
    title: 'HTTP／HTTPS 入口清冊', error: '無法讀取入口收據。', unconfigured: '尚未設定入口收據來源。',
    empty: '目前沒有入口收據。', search: '搜尋網域、後端或來源', status: '所有健康狀態',
    version: '收據版本', compare: '與較早版本比較', route: '路由明細', host: '網域', network: '網段',
    rule: 'HTTP 規則', health: '健康', alerts: '告警', dns: 'DNS', edge: '入口', backend: '後端',
    owner: '維護者', source: '來源證據', verified: '最近驗證', until: 'TLS 到期', changes: '快照差異',
    noChanges: '沒有路由差異', diffError: '無法比較快照。', wildcard: 'Wildcard 規則',
    stale: '證據過期', expired: '憑證已到期', expiring: '憑證即將到期', conflict: '同入口路由需複核',
    healthy: '健康', unhealthy: '故障', unknown: '未知', 'not-configured': '未配置',
    added: '新增', removed: '移除', changed: '變更',
  },
};
const healthStates: Health[] = ['healthy', 'unhealthy', 'unknown', 'not-configured'];
const healthColor: Record<Health, string> = { healthy: 'green', unhealthy: 'red', unknown: 'default', 'not-configured': 'gold' };
const day = 86_400_000;

function routeWarnings(route: Route, context: Route[], now: number, labels: typeof captions.en): string[] {
  const warnings = [];
  const wildcard = route.host.startsWith('*.');
  if (wildcard) warnings.push(labels.wildcard);
  const lastVerificationStale = route.last_verified && now - Date.parse(route.last_verified) > day;
  const staleSources = route.observations.some((receipt) =>
    receipt.state !== 'unknown' && now - Date.parse(receipt.observed_at) > day
    && !route.observations.some((newer) => newer.source === receipt.source
      && newer.state !== 'unknown' && Date.parse(newer.observed_at) > Date.parse(receipt.observed_at)));
  if (lastVerificationStale || staleSources) warnings.push(labels.stale);
  if (route.tls_expiry) {
    const remaining = Date.parse(route.tls_expiry) - now;
    if (remaining < 0) warnings.push(labels.expired);
    else if (remaining <= 14 * day) warnings.push(labels.expiring);
  }
  if (!wildcard && context.some((other) => other.id !== route.id
    && other.host.toLowerCase() === route.host.toLowerCase()
    && other.network === route.network && other.port === route.port
    && other.method === route.method && other.path === route.path && other.backend !== route.backend)) {
    warnings.push(labels.conflict);
  }
  return warnings;
}

export function IngressPage() {
  const { i18n } = useTranslation();
  const zh = i18n.language.startsWith('zh');
  const labels = zh ? captions.zh : captions.en;
  const [inventory, setInventory] = useState<Inventory>();
  const [failed, setFailed] = useState(false);
  const [version, setVersion] = useState<string>();
  const [baseline, setBaseline] = useState<string>();
  const [query, setQuery] = useState('');
  const [health, setHealth] = useState<Health>();
  const [selectedId, setSelectedId] = useState<string>();
  const [difference, setDifference] = useState<{ before: string; after: string; changes: Change[] }>();
  const [diffFailed, setDiffFailed] = useState(false);

  useEffect(() => {
    const request = new AbortController();
    axios.get<Inventory>('/api/ingress/snapshots', { signal: request.signal, timeout: 15_000 })
      .then(({ data }) => setInventory(data))
      .catch(() => { if (!request.signal.aborted) setFailed(true); });
    return () => request.abort();
  }, []);

  const snapshot = inventory?.snapshots.find(({ id }) => id === version) ?? inventory?.snapshots[0];
  const after = snapshot?.id;
  useEffect(() => {
    setDifference(undefined);
    setDiffFailed(false);
    if (!after || !baseline || after === baseline) return;
    const request = new AbortController();
    axios.get<{ before: string; after: string; changes: Change[] }>('/api/ingress/diff', {
      params: { before: baseline, after }, signal: request.signal, timeout: 15_000,
    }).then(({ data }) => setDifference(data))
      .catch(() => { if (!request.signal.aborted) setDiffFailed(true); });
    return () => request.abort();
  }, [after, baseline]);

  if (!inventory && !failed) return <Card loading title={labels.title} />;
  if (failed || !snapshot || !inventory?.configured) return (
    <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
      {failed ? <Alert type="error" showIcon message={labels.error} />
        : <Card title={labels.title}><Empty description={inventory?.configured ? labels.empty : labels.unconfigured} /></Card>}
      <IngressProposals snapshotId="" latest={false} rules={[]} zh={zh} />
    </Space>
  );

  const term = query.trim().toLowerCase();
  const rows = snapshot.rows.filter((route) => (!health || route.health === health)
    && [route.host, route.backend, route.owner, route.source, route.path, route.edge].some((value) => value.toLowerCase().includes(term)));
  const selected = rows.find(({ id }) => id === selectedId) ?? rows[0];
  const now = Date.now();

  return (
    <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
      <Card title={labels.title}>
        <Space wrap style={{ marginBottom: 12 }}>
          <Input.Search aria-label={labels.search} placeholder={labels.search} value={query} onChange={(event) => setQuery(event.target.value)} />
          <Select aria-label={labels.status} allowClear placeholder={labels.status} value={health} style={{ minWidth: 140 }}
            onChange={setHealth} options={healthStates.map((value) => ({ value, label: labels[value] }))} />
          <Select aria-label={labels.version} value={snapshot.id}
            onChange={(id) => { setVersion(id); setBaseline(undefined); setSelectedId(undefined); }}
            options={inventory.snapshots.map(({ id, at }) => ({ value: id, label: at }))} />
          <Select aria-label={labels.compare} allowClear placeholder={labels.compare} value={baseline} onChange={setBaseline}
            style={{ minWidth: 190 }} options={inventory.snapshots.filter(({ at }) => Date.parse(at) < Date.parse(snapshot.at))
              .map(({ id, at }) => ({ value: id, label: at }))} />
        </Space>
        <Table<Route> rowKey="id" dataSource={rows} size="small" scroll={{ x: 670 }} pagination={{ pageSize: 15 }}
          columns={[
            { title: labels.host, render: (_, route) => <button type="button" onClick={() => setSelectedId(route.id)}>{route.host}</button> },
            { title: labels.network, render: (_, route) => `${route.network} · ${route.port}` },
            { title: labels.rule, render: (_, route) => `${route.method} ${route.path}` },
            { title: labels.health, render: (_, route) => <Tag color={healthColor[route.health]}>{labels[route.health]}</Tag> },
            { title: labels.alerts, render: (_, route) => routeWarnings(route, snapshot.rows, now, labels)
              .map((warning) => <Tag color="gold" key={warning}>{warning}</Tag>) },
          ]} />
      </Card>
      {selected && <Card title={labels.route}>
        <Descriptions bordered size="small" column={{ xs: 1, sm: 2, lg: 3 }} items={[
          { key: 'host', label: labels.host, children: selected.host },
          { key: 'dns', label: labels.dns, children: selected.dns },
          { key: 'edge', label: labels.edge, children: selected.edge },
          { key: 'sni', label: 'SNI', children: selected.sni },
          { key: 'backend', label: labels.backend, children: selected.backend },
          { key: 'owner', label: labels.owner, children: selected.owner },
          { key: 'source', label: labels.source, children: `${selected.source} · ${selected.confidence}` },
          { key: 'verified', label: labels.verified, children: selected.last_verified ?? labels.unknown },
          { key: 'tls', label: labels.until, children: selected.tls_expiry ?? labels.unknown },
        ]} />
        {selected.observations.length > 0 && <ul>{selected.observations.map((item, index) => (
          <li key={`${item.source}-${index}`}>
            {[item.source, item.state, item.observed_at, item.revision, item.reference].filter(Boolean).join(' · ')}
          </li>
        ))}</ul>}
      </Card>}
      <IngressProposals snapshotId={snapshot.id} latest={inventory.snapshots[0].id === snapshot.id}
        selected={selected} rules={snapshot.rows} zh={zh} />
      {diffFailed && <Alert type="error" message={labels.diffError} />}
      {difference?.before === baseline && difference?.after === snapshot.id && <Card title={labels.changes}>
        {difference.changes.length ? <ul>{difference.changes.map((change) => (
          <li key={change.id}><Typography.Text strong>{change.id}</Typography.Text>{' '}
            {labels[change.kind]}{change.fields.length ? ` · ${change.fields.join(', ')}` : ''}
          </li>
        ))}</ul> : labels.noChanges}
      </Card>}
    </Space>
  );
}
