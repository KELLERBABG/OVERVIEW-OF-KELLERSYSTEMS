# ClauseLens - Production Docker Image
# The image installs its runtime dependencies at build time (pdfjs-dist for PDF
# extraction); the running container then needs no network egress.

FROM node:20-alpine

# A container must listen on all interfaces for `-p` to reach it; the engine
# itself binds 127.0.0.1 unless HOST is set explicitly.
ENV NODE_ENV=production \
    PORT=3000 \
    HOST=0.0.0.0

WORKDIR /app

# Dependencies first, from the lockfile. Without node_modules inside the image,
# PDF extraction fails for the one thing this image exists for: `analyze` on a
# real PDF, where pdfjs-dist is required.
COPY package.json package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts

# Application sources
COPY clauselens.config.json README.md LICENSE ./
COPY bin ./bin
COPY src ./src

# Every page and directory src/server.js is allowed to serve (PUBLIC_FILES).
# Leaving any of these out silently degrades the product: /trust.html, /pricing
# and friends return 404, and /app answers 503 without studio.html.
COPY index.html studio.html pricing.html docs.html trust.html ./
COPY impressum.html privacy.html terms.html ./
COPY sitemap.xml robots.txt llms.txt llms-full.txt ./
COPY assets ./assets
COPY klauseln ./klauseln
COPY branchen ./branchen
COPY bgb ./bgb
COPY vertraege ./vertraege
# Only the public calculator pages: tools/ also holds internal audit scripts
# (.mjs) and the tools/outreach/ mailer module, none of which may ship.
COPY tools/*.html ./tools/
COPY schema ./schema

# Pre-create the credentials directory as node so a freshly initialized named
# volume (`-v clauselens-home:/home/node/.clauselens`) is writable by USER node.
RUN mkdir -p /home/node/.clauselens && chown node:node /home/node/.clauselens

# Run as unprivileged user
USER node

EXPOSE 3000

# Native healthcheck using Node.js built-in fetch (zero dependencies)
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD node -e "fetch('http://127.0.0.1:' + (process.env.PORT || 3000) + '/api/v1/health').then(r => r.ok ? process.exit(0) : process.exit(1)).catch(() => process.exit(1))"

# Start ClauseLens Server
CMD ["node", "bin/server.js"]
