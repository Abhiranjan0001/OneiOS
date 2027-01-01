# AirPlay route changes and pending workloop requests

A stale dispatch owner can prevent thread activation and stall recovery.
[The event queue](../../runtime/ikernel/src/kevent.rs) samples owner discovery and masked comparison
together. Clear a discovered owner only on matching-address unlock.
For a pending request without another change, the watchdog rechecks
the word. Failed copies, stale requests, other addresses, explicit
owners and live locks cannot trigger recovery. Request a worker
after two stalled passes. Preserve CoreMedia's 100 s watchdog.

## S24 Ultra native 24C69

Use the [native log and matching cache](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-workloop.md), separate from
the hosted Data image. Times are UTC on 16 December 2026.

| Time | Evidence |
| --- | --- |
| 11:08:02.475 | `mediaplaybackd` 239 resynchronized for `LatencyChanged` at PTS 47.974. After disposal and flush it entered rate zero at .527 without the usual renderer change. |
| 11:09:25–42 | Another synchronizer progressed. WebKit GPU 267's `stra` (SetRateAndAnchorTime) hit the `samplebufferrendersynchronizer.xpc` watchdog. PID 328 replaced the listener. |
| 11:28:47–11:30:27 | After the fix, TV connection again stalled at rate zero and `stra` timed out. The replacement timed out on renderer creation (`crea`) 100 s later. |

At first termination workloop 145 had the one active enabled event,
flags 0x191, no delivery, worker request or servicer. Its cached owner
served workloop 225 with another thread waiting. No live lock word or
renderer identity was available. The retest had no active undelivered
knote. [Thread stacks](media-waits.md#playback-and-clock-thread-stacks)
later showed a [clock service startup wait](boot42-clock.md#native-24c69-clock-daemon).

## Validation

On Linux with self-process reads and loopback run
`bash runtime/ikernel/test-host.sh kevent::tests`. The original 28
passes and one ignored test included lock handoff, stale state and one
delivery after matching unlock without another change. Verify the same
service completes the rate change and survives past 100 s. Check
[audible playback through a new track](../airplay-todo.md).
