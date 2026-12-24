# CamLink Player (v2 — Rust Native)

Moniteur console et carte d'acquisition HDMI ultra-basse latence pour Windows, entièrement réécrit en **Rust natif** (sans Electron ni WebView).

Conçu pour les cartes d'acquisition USB HDMI (Elgato Cam Link, Ugreen, AverMedia, MS2109/MS2130, etc.) afin de jouer sur PS5, Nintendo Switch ou Xbox directement sur l'écran du PC.

## Fonctionnalités

- **Capture vidéo native Windows Media Foundation** : négociation des formats (`1080p60`, `720p60`, `1080p120`, `1440p60`, `4K60`, `Auto`), mode `MF_LOW_LATENCY`, détection automatique des cartes d'acquisition.
- **Rendu GPU OpenGL (`glow`) en une passe** :
  - Choix entre **GPU Direct** (latence minimale, sans VSync) et **VSync Fluide** (sans tearing).
  - Réglages image en temps réel sur GPU : **Plage RGB complète (16–235 → 0–255)**, **Netteté CAS**, Contraste, Saturation, Luminosité et format d'écran (`16:9 intégral`, `Remplir`, `Étirer`).
- **Audio WASAPI basse latence** : capture 48 kHz + routage vers n'importe quelle sortie audio Windows, volume, muet (`M`) et décalage de synchronisation audio (`0–250 ms`) avec mesure de latence en direct.
- **Interface sobre et discrète** : dock flottant minimaliste à masquage automatique, HUD de télémétrie épinglable (`T`), captures d'écran PNG instantanées enregistrées dans `Pictures/CamLink Captures` + copiées dans le presse-papiers (`S`), Toujours au premier plan (`P`), anti-mise en veille écran et bilingue FR/EN.
- **Mises à jour GitHub intégrées** : vérification automatique des releases sur `ADTCyan/CamLinkPlayer`, téléchargement avec barre de progression et lancement direct.

## Raccourcis clavier

| Touche | Action |
| :--- | :--- |
| `F` / Double-clic | Plein écran |
| `Esc` | Fermer le panneau ou quitter le plein écran |
| `M` | Couper / réactiver le son |
| `+` / `-` | Ajuster le volume |
| `S` | Capture d'écran PNG (disque + presse-papiers) |
| `T` | Épingler / masquer automatiquement le HUD |
| `P` | Toujours au premier plan |
| `R` | Reconnecter le flux vidéo |
| `H` | Afficher / masquer l'interface |

## Compilation

### Sous Windows (MSVC)

```powershell
cargo build --release
```

### Cross-compilation depuis Linux (MinGW-w64)

```bash
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```
