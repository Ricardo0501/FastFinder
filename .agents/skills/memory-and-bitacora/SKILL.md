---
name: memory-and-bitacora
description: >-
  Maintains compact project memory (docs/MEMORY.md) and an append-only
  chronological logbook (docs/BITACORA.md) to minimize token consumption across
  sessions. Use at session start, after completing any milestone, or when memory
  exceeds 150 lines.
---

# Memory & Bitácora Token-Saving Skill

## When to Activate
- At the start of a new conversation/session on FastFinder.
- After completing any phase, crate, feature, or significant bugfix.
- Whenever `docs/MEMORY.md` approaches or exceeds 150 lines.

## 1. Session Startup Protocol (Save Tokens!)
1. Read `docs/MEMORY.md` in full (it is intentionally compact).
2. Read **only the last 40–60 lines** (last ~3 entries) of `docs/BITACORA.md` using `read_file` with `StartLine` near the end (or inspect line count first).
3. Do NOT scan unrelated files unless the task requires editing them.

## 2. Maintaining `docs/MEMORY.md` (Hard Cap: < 150 Lines)
Keep `docs/MEMORY.md` strictly structured with these sections:
- **Estado Actual:** Current phase, active branch/crate, what works right now.
- **Entorno Verificado:** Toolchain versions, PATH quirks, OS test targets.
- **Decisiones Arquitectónicas Vigentes:** Only active, settled decisions (remove superseded options).
- **Módulos Implementados:** Compact 1-line-per-crate summary.
- **Próximos Pasos Inmediatos:** Top 3–5 concrete next tasks.
- **Trampas / Gotchas Conocidos:** Real bugs or platform pitfalls already hit.

When `docs/MEMORY.md` > 130 lines, prune completed sub-details (they live in `docs/BITACORA.md` and git history) back down below 100 lines.

## 3. Appending to `docs/BITACORA.md`
Append one concise entry at the end of each milestone using this exact format:

```markdown
### [NNN] YYYY-MM-DD — Título corto del hito
- **Fase:** Fase X
- **Cambios:** 2–4 bullets concretos con rutas clave.
- **Verificación:** Comandos ejecutados y resultado real (ej. `cargo test`: X passed; benchmark: Y ms).
- **Siguiente:** Próximo paso exacto.
```
