---
paths:
  - "**/*.html"
  - "**/*.css"
  - "**/_headers"
---
# Websites: no third-party resources

A page must not make the visitor's browser contact a third party: no
external fonts, CDNs, analytics, embeds or tracking pixels. Reason: every
such request hands the third party the visitor's IP address and the page
they are on, without their consent; data protection laws (GDPR, the Swiss
revDSG) need a legal basis for that.

- Serve everything from the site's own origin. Vendor libraries and fonts,
  and keep their licence file next to them.
- Plain outbound links that the visitor clicks are fine.
- Enforce it with a Content-Security-Policy; do not loosen it.
