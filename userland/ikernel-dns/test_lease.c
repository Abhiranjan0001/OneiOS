// SPDX-License-Identifier: MIT
// Run the production reconciliation code against real CoreFoundation values,
// without configd, an interface, or a live DNS service.
#include <CoreFoundation/CoreFoundation.h>
#include <arpa/inet.h>
#include <assert.h>
#include <regex.h>
#include <stdio.h>
#include <string.h>

#define ONEIOS_LEASE_TEST
#define SERVICE_KEY "State:/Network/Service/dev.idroid.en0/"
struct Lease { struct in_addr addr, mask, router; int cellular; };

static CFArrayRef one_address(struct in_addr addr) {
  char text[INET_ADDRSTRLEN];
  assert(inet_ntop(AF_INET, &addr, text, sizeof text));
  CFStringRef value = CFStringCreateWithCString(NULL, text, kCFStringEncodingASCII);
  CFArrayRef array = CFArrayCreate(NULL, (const void**)&value, 1, &kCFTypeArrayCallBacks);
  CFRelease(value);
  return array;
}

static CFDictionaryRef dictionary(const void** keys, const void** values, CFIndex n) {
  return CFDictionaryCreate(NULL, keys, values, n, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
}

#include "lease.inc"

#define WIFI "ABcdEF12-1234-5678-9012-1234567890ab"
#define OTHER "abcdef22-1234-5678-9012-1234567890ab"
#define WIFI_IP CFSTR(STATE_PREFIX WIFI "/IPv4")
#define WIFI_DNS CFSTR(STATE_PREFIX WIFI "/DNS")
#define CELL_IP CFSTR(SERVICE_KEY "IPv4")
#define CELL_DNS CFSTR(SERVICE_KEY "DNS")
#define IP_SETUP CFSTR(SETUP_PREFIX WIFI "/IPv4")
#define IF_SETUP CFSTR(SETUP_PREFIX WIFI "/Interface")
#define DNS_SETUP CFSTR(SETUP_PREFIX WIFI "/DNS")
#define NEW_DICT() CFDictionaryCreateMutable(NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks)
#define VALUE(key) CFDictionaryGetValue(snapshot, key)

static void put(CFMutableDictionaryRef snapshot, CFStringRef key, CFStringRef field, CFTypeRef value) {
  CFMutableDictionaryRef entry = NEW_DICT();
  CFDictionarySetValue(entry, field, value);
  CFDictionarySetValue(snapshot, key, entry);
  CFRelease(entry);
}

static void apply(const void* key, const void* value, void* context) {
  assert(CFStringHasPrefix(key, CFSTR(STATE_PREFIX)));
  CFDictionarySetValue(context, key, value);
}

static void run(CFMutableDictionaryRef snapshot, const struct Lease* lease, int added, int removed) {
  struct LeaseChanges changes = {NEW_DICT(), CFArrayCreateMutable(NULL, 0, &kCFTypeArrayCallBacks)};
  plan_lease(snapshot, lease, &changes);
  assert(CFDictionaryGetCount(changes.set) == added);
  assert(CFArrayGetCount(changes.remove) == removed);
  CFDictionaryApplyFunction(changes.set, apply, snapshot);
  for (int i = 0; i < removed; ++i) CFDictionaryRemoveValue(snapshot, CFArrayGetValueAtIndex(changes.remove, i));
  CFRelease(changes.set);
  CFRelease(changes.remove);
}

int main(void) {
  regex_t pattern;
  assert(!regcomp(&pattern, SETUP_PATTERN, REG_EXTENDED));
  assert(!regexec(&pattern, SETUP_PREFIX WIFI "/Interface", 0, NULL, 0));
  assert(!regexec(&pattern, SETUP_PREFIX WIFI "/IPv4", 0, NULL, 0));
  assert(!regexec(&pattern, SETUP_PREFIX WIFI "/DNS", 0, NULL, 0));
  regfree(&pattern);
  assert(!regcomp(&pattern, STATE_PATTERN, REG_EXTENDED));
  assert(!regexec(&pattern, STATE_PREFIX WIFI "/DNS", 0, NULL, 0));
  assert(!regexec(&pattern, STATE_PREFIX WIFI "/IPv4", 0, NULL, 0));
  assert(!regexec(&pattern, SERVICE_KEY "DNS", 0, NULL, 0));
  assert(regexec(&pattern, SETUP_PREFIX WIFI "/IPv4", 0, NULL, 0));
  assert(regexec(&pattern, STATE_PREFIX WIFI "/IPv6", 0, NULL, 0));
  assert(regexec(&pattern, STATE_PREFIX WIFI "/IPv4/subkey", 0, NULL, 0));
  regfree(&pattern);

  CFMutableDictionaryRef snapshot = NEW_DICT();
  struct Lease lease = {.addr.s_addr = htonl(0xc0000205), .mask.s_addr = htonl(0xffffff00),
                        .router.s_addr = htonl(0xc0000201)};
  run(snapshot, NULL, 0, 0);
  run(snapshot, &lease, 2, 0); // early start, before Setup exists
  assert(VALUE(CELL_IP) && VALUE(CELL_DNS));
  put(snapshot, CFSTR(SETUP_PREFIX OTHER "/Interface"), CFSTR("DeviceName"), CFSTR("pdp_ip0"));
  put(snapshot, IF_SETUP, CFSTR("DeviceName"), CFSTR("en0"));
  put(snapshot, IP_SETUP, CFSTR("ConfigMethod"), CFSTR("DHCP"));
  run(snapshot, &lease, 2, 2);
  assert(!VALUE(CELL_IP) && !VALUE(CELL_DNS));
  assert(CFEqual(property(VALUE(WIFI_IP), CFSTR("InterfaceName")), CFSTR("en0")));
  assert(CFEqual(property(VALUE(WIFI_IP), CFSTR("Router")), CFSTR("192.0.2.1")));
  assert(CFEqual(CFArrayGetValueAtIndex(property(VALUE(WIFI_IP), CFSTR("Addresses")), 0), CFSTR("192.0.2.5")));
  assert(CFEqual(CFArrayGetValueAtIndex(property(VALUE(WIFI_DNS), CFSTR("ServerAddresses")), 0), CFSTR("127.0.0.1")));
  run(snapshot, &lease, 0, 0);
  lease.addr.s_addr = htonl(0xc0000207);
  run(snapshot, &lease, 1, 0); // roam with a different address
  lease.router.s_addr = 0;
  run(snapshot, &lease, 2, 0);
  assert(!property(VALUE(WIFI_IP), CFSTR("Router")));
  assert(property(VALUE(WIFI_DNS), CFSTR("SupplementalMatchDomains")));
  lease.router.s_addr = htonl(0xc0000202);
  run(snapshot, &lease, 2, 0);
  assert(CFEqual(property(VALUE(WIFI_IP), CFSTR("Router")), CFSTR("192.0.2.2")));

  CFDictionaryRemoveValue(snapshot, WIFI_IP);
  run(snapshot, &lease, 1, 0); // missing state after configd recovery
  run(snapshot, NULL, 0, 2);
  run(snapshot, &lease, 2, 0); // same address reused
  lease.cellular = 1;
  run(snapshot, &lease, 2, 2);
  assert(CFEqual(property(VALUE(CELL_IP), CFSTR("InterfaceName")), CFSTR("pdp_ip0")));
  lease.cellular = 0;
  run(snapshot, &lease, 2, 2);

  CFArrayRef custom = one_address((struct in_addr){htonl(0xc0000235)});
  put(snapshot, DNS_SETUP, CFSTR("ServerAddresses"), custom);
  run(snapshot, &lease, 0, 1); // user supplied servers
  assert(!VALUE(WIFI_DNS));
  CFDictionaryRemoveValue(snapshot, DNS_SETUP);
  put(snapshot, WIFI_DNS, CFSTR("ServerAddresses"), custom);
  run(snapshot, &lease, 0, 0); // foreign state
  put(snapshot, WIFI_IP, CFSTR("InterfaceName"), CFSTR("en0"));
  run(snapshot, &lease, 0, 0);
  run(snapshot, NULL, 0, 0);
  assert(VALUE(WIFI_IP) && VALUE(WIFI_DNS));
  CFRelease(custom);
  CFDictionaryRemoveValue(snapshot, WIFI_IP);
  CFDictionaryRemoveValue(snapshot, WIFI_DNS);
  put(snapshot, IP_SETUP, CFSTR("ConfigMethod"), CFSTR("Manual"));
  run(snapshot, &lease, 0, 0);
  put(snapshot, IP_SETUP, CFSTR("ConfigMethod"), CFSTR("DHCP"));
  put(snapshot, CFSTR(SETUP_PREFIX OTHER "/Interface"), CFSTR("DeviceName"), CFSTR("en0"));
  run(snapshot, &lease, 0, 0); // ambiguous en0
  CFRelease(snapshot);
  puts("en0 lease reconciliation passed");
}
