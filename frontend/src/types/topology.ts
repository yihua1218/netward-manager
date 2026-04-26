export type TopologyNodeType = 'network' | 'subnet' | 'router' | 'host' | 'vpn' | 'ssh_key';
export type TopologyEdgeType = 'lan' | 'gateway' | 'vpn' | 'ssh' | 'proxy_jump' | 'trust' | 'route';
export type TopologyStatus = 'ok' | 'warning' | 'error' | 'unknown';

export type TopologyNode = {
  id: string;
  type: TopologyNodeType;
  label: string;
  status?: TopologyStatus;
  metadata?: Record<string, unknown>;
};

export type TopologyEdge = {
  id: string;
  source: string;
  target: string;
  type: TopologyEdgeType;
  label?: string;
  metadata?: Record<string, unknown>;
};

export type TopologyResponse = {
  nodes: TopologyNode[];
  edges: TopologyEdge[];
};
