export type TopologyNodeType = 'network' | 'subnet' | 'router' | 'host' | 'vpn' | 'ssh_key';
export type TopologyEdgeType = 'belongs_to' | 'lan' | 'gateway' | 'vpn' | 'ssh' | 'proxy_jump' | 'trust' | 'route';
export type TopologyStatus = string;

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
  snapshot_version?: string;
  nodes: TopologyNode[];
  edges: TopologyEdge[];
};
