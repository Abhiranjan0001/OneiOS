# Safari during AirPlay, Boots 45 and 47

## Evidence

Boot 45's private `tv-end/ioslog.txt` records Safari asking WebKit to terminate its
unresponsive GPU process at 11:13:42.943 UTC (line 13561333). Three web processes
observed the exit. One became unresponsive again at 11:14:12.640 (line 13639408).
The Boot 47 `camera-native` capture did not show that WebKit exit. The logs contain
57 and 44 libdispatch `EVFILT_SOCK` delete errors respectively across the guest.
Those errors describe a missing registration at deletion. They do not identify
what a socket reported before deletion or what blocked the GPU process. The
captures show no `unknown worker` fatal error. No guest URLs or media data are
needed to reproduce the kernel issues below.

## Socket events

Adapted [tiann/iDroid #1350, 21b3c049](https://github.com/tiann/iDroid/commit/21b3c049ec4dbfe36d23a17a5cd62badad89d46e)
from upstream `kernel/kevent.cpp` to [kevent.rs](../../runtime/ikernel/src/kevent.rs).
The Rust implementation already takes the queue lock on dup and close. It does
not need the C++ lock-elision bitmap.

Four loopback TCP tests failed before the change. A peer FIN with unread bytes
reported a full disconnect. A reset omitted both closed halves and the socket
state. Two watches never started, one on an accepted descriptor and one on an
alias connected through a duplicate. The queue now distinguishes peer FIN from
full close, delivers requested levels only on changes or a new subscription,
and stops requesting the persistent Linux half-close event after delivery.
It leaves pending socket errors to the application. A connect starts the watches
on all waiting aliases. A later dup inherits the pending connection state.

From `runtime/ikernel`, run `cargo test --locked --offline kevent::tests::sock_`.
The tests confirm reading the entire response after FIN, writing back, receiving
the final disconnect, mask changes without replay, alias lifetime, and a reset
with `ECONNRESET` still available to the guest. All 341 enabled host tests passed
with four ignored, along with formatting and the Android arm64 check.

## Device verification

Host tested only. Rebuild `bin/ikernel` with `oneios-tool build ikernel rust`.
The next authorized comparison should exercise a link, a subsequent tap and
back navigation with local playback and during a separately approved AirPlay
session. Compare input delivery, page progress and WebKit process exits in the
same interval. Do not infer a fix for the Boot 45 GPU hang from a TCP test.
These changes leave clocks, media policy and the AirPlay connection untouched.
