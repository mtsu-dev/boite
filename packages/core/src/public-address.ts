import { BlockList, isIP } from 'node:net';

// Exclude private and special-use networks, including carrier NAT, metadata
// services, documentation, benchmarks, multicast and IPv6 transition ranges.
const reserved = new BlockList();
for (const [network, bits] of [
  ['0.0.0.0', 8], ['10.0.0.0', 8], ['100.64.0.0', 10], ['127.0.0.0', 8],
  ['168.63.129.16', 32], ['169.254.0.0', 16], ['172.16.0.0', 12], ['192.0.0.0', 24],
  ['192.0.2.0', 24], ['192.88.99.0', 24], ['192.168.0.0', 16], ['198.18.0.0', 15],
  ['198.51.100.0', 24], ['203.0.113.0', 24], ['224.0.0.0', 3],
] as const) reserved.addSubnet(network, bits);
const unicast = new BlockList();
unicast.addSubnet('2000::', 3, 'ipv6');
reserved.addSubnet('2001::', 23, 'ipv6');
reserved.addSubnet('2001:db8::', 32, 'ipv6');
reserved.addSubnet('2002::', 16, 'ipv6');
reserved.addSubnet('3fff::', 20, 'ipv6');

/**
 * A numeric address on the public internet: not loopback, private, link-local,
 * carrier NAT, multicast or reserved, and for IPv6 global unicast with no zone.
 */
export function publicAddress(address: string): boolean {
  if (isIP(address) === 4) return !reserved.check(address);
  return isIP(address) === 6 && !address.includes('%')
    && unicast.check(address, 'ipv6') && !reserved.check(address, 'ipv6');
}
