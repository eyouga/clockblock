# Packaging and releases

## Server

The container image is published ([ADR 0040](adr/0040-container-image.md));
the rest of the table isn't there yet. For development:
`nix develop -c scripts/dev-postgres.sh start`, then
`cargo run -p clockblock-server -- serve --migrate` with the printed
`CLOCKBLOCK_DATABASE_URL`.

| Target | Deliverable |
|---|---|
| Docker | `ghcr.io/<org>/clockblock-server:<version>` multi-arch (amd64, arm64), distroless |
| Helm | `charts/clockblock`: Deployment, Service, Ingress, migration Job hook, optional bundled PostgreSQL (off by default; use an external/operator-managed DB), ServiceMonitor |
| NixOS | `services.clockblock-server` module in a flake: DB setup, secrets via file options, OIDC settings |

Example NixOS:
```nix
services.clockblock-server = {
  enable = true;
  publicUrl = "https://clockblock.example.org";
  database.createLocally = true;
  oidc = {
    issuer = "https://auth.example.org/application/o/clockblock/";
    clientId = "clockblock";
    clientSecretFile = "/run/secrets/clockblock-oidc";
    adminClaim = "groups";
    adminValue = "clockblock-admins";
  };
};
```

## Clients

| Platform | Deliverable |
|---|---|
| Linux | NixOS module (`services.clockblock-client`), `.deb`/`.rpm` later, AUR community |
| macOS | Signed + notarised `.pkg` (daemon + agent + app) |
| Android | F-Droid (primary), APK releases, Play Store later (accessibility policy) |
| iOS | TestFlight/App Store, later: Apple must approve the entitlement for the app and each extension ([ios.md](ios.md#account-and-entitlements)) |
| Browser | AMO, Chrome Web Store; policy templates for force-install |

## Releases

- The apps are published as GitHub pre-releases: raise `version` in
  `Cargo.toml` (and the extension's, if it changed), commit, then
  `git tag apps-v<version>` and push the tag
  ([ADR 0044](adr/0044-alpha-releases.md), text in [alpha.md](alpha.md)). The
  server's image has its own tag ([ADR 0040](adr/0040-container-image.md)).
- One version for the workspace; server and core share protocol version
  constants from `proto/`.
- Changelog per release notes protocol/schema changes and deprecations.
- Reproducible builds where practical (Nix).
