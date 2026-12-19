# freefall

## Getting Started

### Prerequisites

- **[Node.js](https://nodejs.org/)** v22 or higher
- **[Bun](https://bun.sh/)** v1.2 or higher
- **[Rust](https://www.rust-lang.org/tools/install)** (latest stable, needed for native builds)

> [!NOTE]
> Building native apps requires additional platform-specific tools (e.g., Xcode, Android Studio, C++ Build Tools).
> See Tauri's [Prerequisites Guide](https://v2.tauri.app/start/prerequisites/) for details.

### Development

```bash
bun install
bun run dev
```

This starts both the web app (Vite prints its local URL) and the native desktop app in parallel.

### Commands

```bash
bun run dev                  # Start all apps in dev mode
bun run build                # Build everything
bun run check                # Check formatting and lint rules
bun run fix                  # Auto-fix formatting and lint issues
bun run typecheck            # TypeScript validation across all workspaces
bun run web dev              # Web app only
bun run tauri dev            # Desktop app only
bun run tauri android dev    # Android app
bun run tauri ios dev        # iOS app
bun run shadcn add           # Add shadcn/ui components to packages/ui
bun run clean                # Clean all build outputs
```

### Experimental: FrankenThreeD

The native app can run [FrankenThreeD](https://frankenthreed.com/) over its 3D scenes. It's off unless you build with its config, and you install it yourself, under its own licence. Read [the guide](https://sveltyzer.pages.dev/en/docs/guides/frankenthreed) first.

```bash
bun run tauri build --config src-tauri/tauri.f3d.conf.json
```

### Monorepo Structure

```
apps/
  web/                → SvelteKit (SSR): web app, landing page, docs
  native/             → SvelteKit (static) + Tauri 2: desktop and mobile

packages/
  core/               → Business logic: pages, stores, hooks, providers, config
  ui/                 → Design system: shadcn/ui primitives, themes, styles
  i18n/               → Type-safe translations with Paraglide (SSR & static)
  3d/                 → Optional Threlte 3D scenes
  typescript-config/  → Shared TypeScript configs
```

### Configuration

Before deploying or sharing your project, update the site metadata (URLs, headline, and description) in:
`packages/core/src/config/site.ts`

---

<div align="center">
  <sub>Built with <b><a href="https://github.com/stepupgaming/sveltyzer">Sveltyzer</a></b> - Accelerate your cross-platform app development</sub>
</div>
