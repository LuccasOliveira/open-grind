# Open Grind — Self-Hosted Web Edition (Single-User)

Esta adaptação permite rodar o **Open Grind** em um servidor pessoal (ou Docker) e acessá-lo pelo navegador.

## Arquitetura

- **Frontend (`src/lib/web-shim/`):** quando compilado com `OPEN_GRIND_WEB=1`, o Vite redireciona os imports `@tauri-apps/*` para shims web que enviam comandos via `POST /api/invoke/<cmd>`, recebem eventos via WebSocket `/api/events` e carregam mídia via `/media/<target>`.
- **Backend (`src-tauri/crates/web-server/`):** servidor HTTP/WebSocket em Rust (`axum`) que mantém uma única instância de `grindr::GrindrClient` (single-user), persiste sessão/dispositivo em `OPEN_GRIND_DATA_DIR` e inclui proteções contra SSRF e path injection no bridge REST.

## Como rodar com Docker

```bash
docker build -f Dockerfile.web -t open-grind-web .
docker run -d \
  --name open-grind-web \
  -p 127.0.0.1:8080:8080 \
  -v open_grind_data:/data \
  -e OPEN_GRIND_WEB_TOKEN="seu-token-secreto-aqui" \
  open-grind-web
```

> **Segurança:** se você expor a porta fora de `127.0.0.1` (por exemplo via reverse proxy HTTPS), defina `OPEN_GRIND_WEB_TOKEN` (ou proteja via Tailscale / Cloudflare Access) para impedir acesso não autorizado à sua sessão.

## Como rodar localmente (Desenvolvimento)

1. Suba o backend Rust:
   ```bash
   cargo run --manifest-path src-tauri/Cargo.toml -p open-grind-web-server --bin open-grind-web
   ```
2. Em outro terminal, suba o frontend em modo web:
   ```bash
   bun run dev:web
   ```
3. Acesse `http://localhost:1420`.

## Limitações atuais desta base inicial

- Login via **e-mail e senha** implementado; fluxos OAuth nativos (Google/Facebook/Apple) ainda não estão disponíveis no modo web.
- Uploads de mídia e gravação de voz nativos ainda retornam `501` no servidor web (precisam de endpoints HTTP multipart dedicados).
