# Security policy

## Supported versions

Only the [latest release](https://github.com/nicoflbr/ToxiCount/releases/latest) gets fixes.

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately through GitHub: [Report a vulnerability](https://github.com/nicoflbr/ToxiCount/security/advisories/new). You will get an answer as soon as possible, usually within a week.

Especially interesting:

- the statistics page (`127.0.0.1:8770`) or the phone gallery (port 8772) being reachable or abusable from outside,
- chat messages from other players influencing the rating beyond their own rating (prompt injection),
- the world leaderboard server accepting forged or other players' data,
- the installer, setup or automatic update running anything that was not downloaded from the official source.
