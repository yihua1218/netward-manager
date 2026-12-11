import { useEffect, useMemo, useRef } from 'react';
import cytoscape, { Core } from 'cytoscape';
import type { TopologyEdge, TopologyNode } from '../../types/topology';

type TopologyGraphProps = {
  nodes: TopologyNode[];
  edges: TopologyEdge[];
  selectedNodeTypes?: string[];
  selectedEdgeTypes?: string[];
  layoutName?: 'breadthfirst' | 'cose' | 'circle' | 'grid';
  searchQuery?: string;
  onSelectNode?: (node: TopologyNode) => void;
  onSelectEdge?: (edge: TopologyEdge) => void;
};

const stylesheet: any[] = [
  {
    selector: 'node',
    style: {
      label: 'data(label)',
      'text-valign': 'center',
      'text-halign': 'center',
      width: 58,
      height: 58,
      'font-size': 10,
      'font-weight': 600,
      color: '#1d1d1f',
      'background-color': '#ffffff',
      'border-width': 2,
      'border-color': '#8e8e93',
      'text-wrap': 'wrap',
      'text-max-width': 88,
    },
  },
  {
    selector: 'node[type = "network"]',
    style: {
      shape: 'round-rectangle',
      'background-color': '#f5f5f7',
      'border-color': '#6e6e73',
      width: 84,
      height: 48,
    },
  },
  {
    selector: 'node[type = "router"]',
    style: {
      shape: 'round-rectangle',
      'background-color': '#e7f1ff',
      'border-color': '#0071e3',
    },
  },
  {
    selector: 'node[type = "host"]',
    style: {
      shape: 'ellipse',
      'background-color': '#eaf7ef',
      'border-color': '#20a67a',
    },
  },
  {
    selector: 'node[type = "subnet"]',
    style: {
      shape: 'round-rectangle',
      'background-color': '#fff7e6',
      'border-color': '#f5a524',
      width: 104,
      height: 48,
      'font-size': 11,
    },
  },
  {
    selector: 'node[type = "vpn"]',
    style: {
      shape: 'hexagon',
      'background-color': '#f3e8ff',
      'border-color': '#8e44ad',
    },
  },
  {
    selector: 'node[type = "ssh_key"]',
    style: {
      shape: 'diamond',
      'background-color': '#f2f2f7',
      'border-color': '#424245',
    },
  },
  {
    selector: 'node[status = "ok"]',
    style: { 'border-width': 3 },
  },
  {
    selector: 'node[status = "warning"]',
    style: { 'border-color': '#f5a524' },
  },
  {
    selector: 'node[status = "error"]',
    style: { 'border-color': '#d92d20' },
  },
  {
    selector: 'node[status = "historical"]',
    style: { 'border-style': 'dashed', 'border-color': '#8e8e93' },
  },
  {
    selector: 'edge[freshness = "historical"]',
    style: { 'line-style': 'dashed' },
  },
  {
    selector: 'edge',
    style: {
      label: 'data(label)',
      width: 2,
      'curve-style': 'bezier',
      'target-arrow-shape': 'triangle',
      'target-arrow-color': '#6e6e73',
      'line-color': '#6e6e73',
      'font-size': 9,
      color: '#424245',
      'text-background-color': '#ffffff',
      'text-background-opacity': 0.85,
      'text-background-padding': 2,
    },
  },
  {
    selector: 'edge[type = "vpn"]',
    style: {
      'line-style': 'dashed',
      'line-color': '#8e44ad',
      'target-arrow-color': '#8e44ad',
    },
  },
  {
    selector: 'edge[type = "trust"]',
    style: {
      'line-style': 'dotted',
      'line-color': '#424245',
      'target-arrow-color': '#424245',
    },
  },
  {
    selector: 'edge[type = "proxy_jump"]',
    style: {
      'line-style': 'dashed',
      'line-color': '#0071e3',
      'target-arrow-color': '#0071e3',
    },
  },
  {
    selector: 'edge[type = "gateway"]',
    style: {
      width: 3,
      'line-color': '#f5a524',
      'target-arrow-color': '#f5a524',
    },
  },
  {
    selector: '.search-match',
    style: {
      'background-color': '#fff1b8',
      'border-color': '#faad14',
      'border-width': 5,
      'z-index': 20,
    },
  },
  {
    selector: ':selected',
    style: {
      'border-color': '#ff375f',
      'line-color': '#ff375f',
      'target-arrow-color': '#ff375f',
      'border-width': 5,
    },
  },
];

export function TopologyGraph({
  nodes,
  edges,
  selectedNodeTypes,
  selectedEdgeTypes,
  layoutName = 'cose',
  searchQuery = '',
  onSelectNode,
  onSelectEdge,
}: TopologyGraphProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const cyRef = useRef<Core | null>(null);

  const graph = useMemo(() => {
    const allowedNodes = selectedNodeTypes?.length ? new Set(selectedNodeTypes) : null;
    const allowedEdges = selectedEdgeTypes?.length ? new Set(selectedEdgeTypes) : null;
    const visibleNodes = nodes.filter((node) => !allowedNodes || allowedNodes.has(node.type));
    const visibleNodeIds = new Set(visibleNodes.map((node) => node.id));
    const visibleEdges = edges.filter((edge) => {
      if (allowedEdges && !allowedEdges.has(edge.type)) return false;
      return visibleNodeIds.has(edge.source) && visibleNodeIds.has(edge.target);
    });
    return { nodes: visibleNodes, edges: visibleEdges };
  }, [edges, nodes, selectedEdgeTypes, selectedNodeTypes]);

  useEffect(() => {
    if (!containerRef.current) return;
    cyRef.current?.destroy();
    const cy = cytoscape({
      container: containerRef.current,
      elements: [
        ...graph.nodes.map((node) => ({
          data: {
            id: node.id,
            label: nodeDisplayLabel(node),
            type: node.type,
            status: node.status,
            metadata: node.metadata,
          },
        })),
        ...graph.edges.map((edge) => ({
          data: {
            id: edge.id,
            source: edge.source,
            target: edge.target,
            label: edge.label,
            type: edge.type,
            freshness: edge.label?.endsWith('(historical)') ? 'historical' : 'observed',
            metadata: edge.metadata,
          },
        })),
      ],
      style: stylesheet,
      layout: { name: layoutName, animate: false, fit: true, padding: 34 },
      wheelSensitivity: 0.18,
    });
    cy.on('tap', 'node', (event) => {
      const id = event.target.id();
      const node = nodes.find((item) => item.id === id);
      if (node) onSelectNode?.(node);
    });
    cy.on('tap', 'edge', (event) => {
      const id = event.target.id();
      const edge = edges.find((item) => item.id === id);
      if (edge) onSelectEdge?.(edge);
    });
    cyRef.current = cy;
    return () => {
      cy.destroy();
      if (cyRef.current === cy) cyRef.current = null;
    };
  }, [edges, graph.edges, graph.nodes, layoutName, nodes, onSelectEdge, onSelectNode]);

  useEffect(() => {
    const cy = cyRef.current;
    if (!cy) return;
    cy.elements().removeClass('search-match');
    const needle = searchQuery.trim().toLowerCase();
    if (!needle) return;
    for (const node of graph.nodes) {
      const haystack = [
        node.id,
        node.label,
        node.type,
        ...Object.values(node.metadata || {}).map((value) => String(value ?? '')),
      ].join(' ').toLowerCase();
      if (haystack.includes(needle)) {
        cy.getElementById(node.id).addClass('search-match');
      }
    }
  }, [graph.nodes, searchQuery]);

  return <div ref={containerRef} className="topology-canvas" />;
}

function nodeDisplayLabel(node: TopologyNode) {
  return node.label;
}
