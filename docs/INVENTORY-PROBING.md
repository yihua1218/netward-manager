# Inventory, Probe Login, OpenWrt, and VPN Discovery

## SSH Host Probe

Probe Login attempts SSH access to selected hosts or all active hosts. It records:

- successful or failed login timestamps
- Linux distribution from `/etc/os-release`
- OpenWrt detection
- `authorized_keys`
- network interfaces from `ip addr`
- IPv4 and IPv6 default routes
- gateway MAC from ARP/neigh data

## OpenWrt Routers

When a host is detected as OpenWrt, it is also shown in Router Inventory.

OpenWrt client discovery collects:

- `/tmp/dhcp.leases`
- `/tmp/hosts/odhcpd`
- `/tmp/odhcpd/dhcp.leases`
- `ip neigh show`
- `arp -an`

Client entries record router, source, IP, MAC, hostname, interface, lease expiry, and raw line.

## Network Topology

Networks are grouped by:

- network CIDR
- default gateway IP
- default gateway MAC

This means two hosts with the same subnet and gateway IP can still be treated as different networks when the gateway MAC differs.

## OpenVPN Discovery

Probe collects common OpenVPN locations:

- `/etc/openvpn/*.conf`
- `/etc/openvpn/server/*.conf`
- `/etc/openvpn/client/*.conf`
- OpenWrt `/etc/config/openvpn`

Common secret-bearing fields are redacted before storage.
