# Verify AirPlay on the Galaxy S24 Ultra

Use a TV on the same Wi-Fi network. On 2026-12-16, iKernel iOS 27.3
24C69 connected through Control Center. Test each route independently.
Keep [logs](port-handoff/native-pull-log.md) private and mirror only
non-sensitive content.

| Route | Phone and TV evidence | Acceptance test |
|---|---|---|
| Screen Mirroring | Reference tracking restored motion after a frozen first picture. Keyframe recovery produced a clear but slow picture. The later adaptive build ran Safari without a measured mirror session. | Open and close Control Center, scroll, rotate and play fullscreen. Compare stalls, trails and input delay. Stop and reconnect. |
| [Safari video](https://www.youtube.com/watch?v=4BijeKQ1MxA) | Selecting the TV first initially delivered audio only. A later run showed a video-capable WebKit route and reported playback. | Stop mirroring. Start and unmute the video, then choose the TV. Verify a full track of moving video with synchronized sound. Seek, pause, resume and disconnect. Repeat with TV selected first. |
| [YouTube Music](https://music.youtube.com/watch?v=I79qrognK-I) | The track was audible. After an earlier delayed start the receiver advanced to 174.69 of 199.53 s. | Start cold, play past the former 100 s watchdog, seek, switch tracks and return to speaker. Check delays, service restarts and reconnection. |

Compare `EncDrops`, `SinkODrops` and `Bytes` during equivalent motion.
One session needed 448 restores for 805 pictures. See
[reference recovery and bitrate](port-handoff/airplay-codec.md),
[media waits](port-handoff/media-waits.md) and
[local clock checks](port-handoff/boot42-clock.md#native-24c69-clock-daemon).
Local decode and empty queues cannot establish receiver playback. External
gPTP synchronization remains unverified.

The [original host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/airplay-todo.md#L37-L39) and stopped-root clock test passed.
The last Safari session reached 49.9 °C case temperature. Testing stopped
and One UI returned in place. Keep [thermal and return safeguards](hardware-power.md)
active throughout.
