import { Alert, Button, Card, Descriptions, Empty, Select, Space, Tag, Typography } from 'antd';
import axios from 'axios';
import { useEffect, useState } from 'react';

type Rule = {
  id: string; host: string; network: string; port: 80 | 443; method: string; path: string;
  edge: string; sni: string; owner: string; backend: string;
};
type Stage = 'pending' | 'approved' | 'rejected' | 'validated' | 'rolled_back';
type Action = 'approve' | 'reject' | 'simulate_healthy' | 'simulate_unhealthy';
type Proposal = {
  id: string; snapshot_id: string; revision: number; stage: Stage; expires_at: string;
  effective_backend: string | null;
  preview: { scope: Omit<Rule, 'id' | 'backend'>; before: string; after: string; conflicts_before: string[]; conflicts_after: string[] };
  audit: Array<{ actor: string; at: string; event: string }>;
};
type Register = { proposals: Proposal[]; synthetic_enabled: boolean };

const messages = {
  en: {
    title: 'Ingress change proposals', before: 'Current backend', after: 'Proposed backend', scope: 'Exact rule',
    target: 'Select an existing backend in this scope', create: 'Create proposal', history: 'Saved proposals',
    oldConflicts: 'Current route conflicts', newConflicts: 'Proposed route conflicts', clear: 'None detected',
    approve: 'Approve for dry run', reject: 'Reject', passing: 'Simulate healthy', failing: 'Simulate health failure',
    expiry: 'Expires', version: 'Baseline / revision', effective: 'Final simulated backend', audit: 'Audit history', empty: 'No proposals yet.',
    latest: 'Select the most recent snapshot to create a proposal.', failed: 'Proposal request failed.',
    inactive: 'Synthetic adapter is disabled.', pending: 'Pending review', approved: 'Approved for dry run',
    rejected: 'Rejected', validated: 'Synthetic validation passed', rolled_back: 'Synthetic baseline restored',
    stale_baseline: 'Snapshot changed. Reload the inventory and start a new proposal.',
    stale_revision: 'Proposal changed. Reload its current version before retrying.',
    scope_mismatch: 'The rules do not share an exact ingress scope.',
    route_conflict: 'The proposed route still conflicts with another rule.',
    proposal_expired: 'The proposal expired.', invalid_transition: 'This action is no longer available.',
    synthetic_adapter_disabled: 'Only explicitly enabled synthetic domains can use the simulation.',
  },
  zh: {
    title: '入口變更提案', before: '現行後端', after: '候選後端', scope: '精確規則',
    target: '選擇同範圍內既有後端', create: '建立提案', history: '已儲存的提案',
    oldConflicts: '現行路由衝突', newConflicts: '候選路由衝突', clear: '未發現',
    approve: '核准乾跑', reject: '退回', passing: '模擬健康通過', failing: '模擬健康失敗',
    expiry: '有效期限', version: '基準／版本', effective: '模擬結束的後端', audit: '稽核歷史', empty: '目前沒有提案。',
    latest: '請選取最新快照才能建立提案。', failed: '無法完成提案操作。',
    inactive: '合成介接器未啟用。', pending: '待審核', approved: '已核准乾跑',
    rejected: '已退回', validated: '合成驗證通過', rolled_back: '已恢復合成基準',
    stale_baseline: '快照已更新。請重新載入清冊並建立新提案。',
    stale_revision: '提案版本已更新。請確認最新內容後再試。',
    scope_mismatch: '兩條規則的網域、入口或權限範圍不符。',
    route_conflict: '候選路由仍與其他規則衝突。',
    proposal_expired: '提案已過期。', invalid_transition: '目前不能執行這項操作。',
    synthetic_adapter_disabled: '只允許已啟用的合成介接器驗證合成網域。',
  },
};

function sameScope(a: Rule, b: Rule) {
  return a.host.toLowerCase() === b.host.toLowerCase() && a.network === b.network && a.port === b.port
    && a.edge === b.edge && a.owner === b.owner && a.sni.toLowerCase() === b.sni.toLowerCase();
}

export function IngressProposals({ snapshotId, latest, selected, rules, zh }: {
  snapshotId: string; latest: boolean; selected?: Rule; rules: Rule[]; zh: boolean;
}) {
  const labels = zh ? messages.zh : messages.en;
  const [register, setRegister] = useState<Register>();
  const [target, setTarget] = useState<string>();
  const [proposalId, setProposalId] = useState<string>();
  const [failure, setFailure] = useState<string>();
  const [busy, setBusy] = useState(false);
  const proposal = register?.proposals.find(({ id }) => id === proposalId) ?? register?.proposals[0];
  const options = selected ? rules.filter((row) => sameScope(selected, row) && row.backend !== selected.backend
    && Boolean(row.backend) && row.backend !== 'unknown') : [];
  const selectedTarget = options.find(({ id }) => id === target);

  useEffect(() => {
    const controller = new AbortController();
    axios.get<Register>('/api/ingress/proposals', { signal: controller.signal, timeout: 15_000 })
      .then(({ data }) => setRegister(data))
      .catch(() => { if (!controller.signal.aborted) setFailure('failed'); });
    return () => controller.abort();
  }, []);

  async function submit(endpoint: string, payload: object) {
    setFailure(undefined);
    setBusy(true);
    try {
      const { data } = await axios.post<Proposal>(endpoint, payload, { timeout: 15_000 });
      setRegister((current) => current && ({
        ...current,
        proposals: [data, ...current.proposals.filter(({ id }) => id !== data.id)],
      }));
      setProposalId(data.id);
    } catch (error) {
      const code: unknown = axios.isAxiosError(error) ? error.response?.data?.error : null;
      setFailure(typeof code === 'string' && Object.hasOwn(labels, code) ? code : 'failed');
      if (code === 'stale_revision') {
        axios.get<Register>('/api/ingress/proposals', { timeout: 15_000 })
          .then(({ data }) => setRegister(data)).catch(() => {});
      }
    } finally {
      setBusy(false);
    }
  }

  function transition(action: Action) {
    if (proposal) void submit(`/api/ingress/proposals/${proposal.id}`, { action, expected_revision: proposal.revision });
  }

  const scope = proposal?.preview.scope;
  const isSynthetic = scope && /\.(test|invalid|example)$/i.test(scope.host);
  return <Card title={labels.title} loading={!register && !failure}>
    <Space orientation="vertical" style={{ width: '100%' }}>
      {failure && <Alert type="error" message={labels[failure as keyof typeof labels]} />}
      {!latest && <Typography.Text type="secondary">{labels.latest}</Typography.Text>}
      {selected && <Space wrap>
        <Typography.Text>{selected.host} · {selected.method} {selected.path}</Typography.Text>
        <Select aria-label={labels.target} style={{ minWidth: 225 }} placeholder={labels.target}
          disabled={!latest || busy} value={selectedTarget?.id} onChange={setTarget}
          options={options.map((row) => ({ value: row.id, label: `${row.backend} · ${row.method} ${row.path}` }))} />
        <Button disabled={!latest || !selectedTarget || busy} onClick={() => selectedTarget && void submit('/api/ingress/proposals', {
          snapshot_id: snapshotId, route_id: selected.id, replacement_route_id: selectedTarget.id,
        })}>{labels.create}</Button>
      </Space>}
      {!proposal || !scope ? <Empty description={labels.empty} /> : <>
        <Select aria-label={labels.history} value={proposal.id} onChange={setProposalId}
          options={register?.proposals.map((item) => ({
            value: item.id, label: `${item.preview.scope.host} · ${labels[item.stage]} · ${item.id.slice(0, 8)}`,
          }))} />
        <Descriptions size="small" bordered column={{ xs: 1, sm: 2 }} items={[
          { key: 'scope', label: labels.scope, children: `${scope.network} · ${scope.host}:${scope.port} · ${scope.method} ${scope.path} · ${scope.sni}` },
          { key: 'stage', label: labels.history, children: <Tag>{labels[proposal.stage]}</Tag> },
          { key: 'before', label: labels.before, children: proposal.preview.before },
          { key: 'after', label: labels.after, children: proposal.preview.after },
          { key: 'old', label: labels.oldConflicts, children: proposal.preview.conflicts_before.join(', ') || labels.clear },
          { key: 'new', label: labels.newConflicts, children: proposal.preview.conflicts_after.join(', ') || labels.clear },
          { key: 'expiry', label: labels.expiry, children: proposal.expires_at },
          { key: 'version', label: labels.version, children: `${proposal.snapshot_id} / ${proposal.revision}` },
          { key: 'effective', label: labels.effective, children: proposal.effective_backend ?? '—' },
        ]} />
        {proposal.stage === 'pending' && <Space wrap>
          <Button disabled={busy || !!proposal.preview.conflicts_after.length} onClick={() => transition('approve')}>{labels.approve}</Button>
          <Button disabled={busy} onClick={() => transition('reject')}>{labels.reject}</Button>
        </Space>}
        {proposal.stage === 'approved' && (register?.synthetic_enabled && isSynthetic ? <Space wrap>
          <Button disabled={busy} onClick={() => transition('simulate_healthy')}>{labels.passing}</Button>
          <Button disabled={busy} onClick={() => transition('simulate_unhealthy')}>{labels.failing}</Button>
        </Space> : <Typography.Text type="secondary">{labels.inactive}</Typography.Text>)}
        <Typography.Text strong>{labels.audit}</Typography.Text>
        <ol>{proposal.audit.map((item, index) => (
          <li key={index}>{item.at} · {item.event} · {item.actor}</li>
        ))}</ol>
      </>}
    </Space>
  </Card>;
}
