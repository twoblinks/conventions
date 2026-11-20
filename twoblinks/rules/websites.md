---
paths:
  - "**/*.html"
  - "**/*.css"
  - "**/_headers"
---
# Websites: no third-party resources

A page must not make the visitor's browser contact a third party: no
external fonts, CDNs, analytics, embeds or tracking pixels. Reason: privacy
under Swiss revDSG.

- Serve everything from our own origin. Vendor libraries and fonts, and keep
  their licence file next to them.
- Plain outbound links that the visitor clicks are fine.
- Enforce it with a Content-Security-Policy; do not loosen it.
