# OpenDisplay docs content

Markdown here becomes https://opendisplay.app/docs/ at build time
(`tools/docs.mjs`, run by `pnpm build`). This README is not published.

## Add a page

Create `content/docs/<section>/<slug>.md` with frontmatter; it is published at
`/docs/<section>/<slug>/` and appears in the left nav, prev/next links and
`sitemap.xml` automatically. A new section needs an `index.md` in its folder.

```md
---
title: Install the Linux sender      # <h1> and <title>
nav: Install                         # optional: shorter label for nav and breadcrumbs
description: One or two sentences.   # meta description, social cards, lead paragraph
order: 1                             # position among its siblings (lower first)
updated: 2026-10-22                  # optional: shown on the page and used as sitemap lastmod
---

## First heading (start at ##; the title is the h1)
```

## Writing notes

- Link other pages site-absolute with a trailing slash: `[Install](/docs/linux/install/)`.
  The build rewrites these to relative links so they work on any host path.
- Headings get ids from their text (`## Start on login` → `#start-on-login`);
  renaming a heading breaks links to it.
- Plain GitHub-flavoured markdown: tables, fenced code blocks, lists. Code is
  shown as is, without highlighting. No HTML-only features or client JS.
- Images: put a PNG or WebP next to the page (`content/docs/mac/receiver@2x.webp`)
  and link it site-absolute, with alt text that says what it shows:
  `![The receiver window, waiting for a Mac](/docs/mac/receiver@2x.webp)`.
  The build copies it to the same path and sizes the `<img>` from the file,
  at half its pixels for an `@2x` name. Crop screenshots to the window or
  popover, with no personal names, hostnames or wallpaper in them.
- Each page is also published as markdown at `/docs/<section>/<slug>/index.md`
  and listed in `/llms.txt`, for assistants and crawlers. The `description`
  is the summary they see first, so make it say what the page answers.
- Check the result with `npx pnpm@10.33.0 build` and `python3 -m http.server -d docs`,
  then open http://localhost:8000/docs/.
