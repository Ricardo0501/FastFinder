# Contribuir a FastFinder

¡Gracias por tu interés en contribuir a **FastFinder**!

## Estrategia de Ramas

- **`main`**: Rama estable de producción. Solo recibe merges probados desde `develop` o *hotfixes* críticos; cada tag `vX.Y.Z` en `main` dispara automáticamente la publicación de instaladores en GitHub Releases.
- **`develop`**: Rama principal de integración donde aterrizan las nuevas funcionalidades y mejoras antes de pasar a `main`.
- **Ramas de trabajo**: Crea ramas desde `develop` siguiendo el prefijo `feat/<tema>` o `fix/<tema>` (por ejemplo, `feat/macos-fsevents`).

## Reglas de Calidad Antes de Abrir un Pull Request

1. Mantén el núcleo (`ff-core`, `ff-index`, `ff-query`, `ff-search`) **100% libre de dependencias de UI o APIs de un solo SO**.
2. Aísla llamadas nativas en `crates/ff-platform/src/{windows,macos,linux}` detrás de `#[cfg(target_os = "...")]`.
3. Evita `.unwrap()` o `.expect()` en rutas de producción.
4. Ejecuta y valida en verde todos los checks locales:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cd apps/ff-desktop
npm run build
```
