# CamLink Player

**Moniteur console et carte d'acquisition HDMI ultra-basse latence — Windows & Linux (Rust natif).**

CamLink Player permet de jouer sur PS5, Nintendo Switch, Xbox ou toute autre source HDMI directement sur votre écran PC via une carte d'acquisition USB (Elgato Cam Link, Ugreen, AverMedia, MS2109/MS2130, ShadowCast, etc.).

Entièrement réécrit de zéro en **Rust natif** pour la **v2.0.0** (sans Electron ni Chromium), l'application pèse ~6 Mo, démarre instantanément et repose directement sur les API système (Windows Media Foundation, WASAPI, V4L2, OpenGL).

---

## Téléchargement & Installation

Téléchargez la dernière version depuis la page [**Releases**](https://github.com/ADTCyan/CamLinkPlayer/releases/latest) :

### Windows (x64)
- **Installeur (recommandé)** : `CamLinkPlayer-Setup-2.0.0.exe` — assistant d'installation FR/EN, raccourcis Menu Démarrer et Bureau, désinstalleur Windows intégré.
- **Version portable** : `CamLinkPlayer-windows-x64.exe` — exécutable autonome sans installation.

### Linux (Debian / Ubuntu x64)
- **Paquet `.deb`** :
  ```bash
  sudo apt install ./camlink-player_2.0.0_amd64.deb
  ```
- **Binaire autonome** : `camlink-player-linux-x64` (`chmod +x camlink-player-linux-x64 && ./camlink-player-linux-x64`).

---

## Fonctionnalités (v2.0.0)

- **Capture vidéo native basse latence**
  - **Windows** : Windows Media Foundation (`MF_LOW_LATENCY`) avec négociation automatique des formats (`1080p60`, `720p60`, `1080p120`, `1440p60`, `4K60`, `Auto`).
  - **Linux** : Video4Linux2 (`V4L2`, MJPG & YUYV) avec détection automatique des cartes d'acquisition USB.
  - Reconnexion rapide (`R`) et détection automatique de perte de signal.
- **Rendu GPU OpenGL en une passe**
  - Mode **GPU Direct** (latence minimale, sans VSync sous Windows) ou **VSync Fluide** (sans tearing).
  - Traitement d'image GPU temps réel sans latence ajoutée : **Plage RGB complète (`16–235 → 0–255`)** pour des noirs HDMI profonds, **Netteté GPU (CAS)**, Contraste, Saturation, Luminosité et format d'écran (`16:9 intégral`, `Remplir`, `Étirer`).
- **Audio basse latence & routage**
  - **Windows (WASAPI)** et **Linux (ALSA / PipeWire / PulseAudio via CPAL)**.
  - Sélection libre de l'entrée audio (ou mode sans audio) et de la sortie audio PC (casque, haut-parleurs ou sortie système par défaut).
  - Volume (`0–100%`), muet (`M`), compensation de synchronisation audio (`0–250 ms` avec raccourcis `0 ms`, `35 ms`, `65 ms`) et mesure de latence en direct.
- **Interface sobre et discrète**
  - Dock flottant minimaliste à masquage automatique avec 4 onglets (*Flux*, *Audio*, *Image*, *Système*).
  - HUD de télémétrie compact (résolution, FPS, frame time en `ms`, mode GPU, latence audio) épinglable (`T`).
  - Captures d'écran PNG instantanées (`S`) enregistrées dans `Pictures/CamLink Captures` et copiées automatiquement dans le presse-papiers.
  - Toujours au premier plan (`P`), anti-mise en veille de l'écran, priorité processus élevée, persistance des réglages et interface bilingue **Français / English**.
- **Mises à jour silencieuses en arrière-plan**
  - Vérification automatique des nouvelles releases sur GitHub au démarrage (ou manuellement dans *Système*).
  - Téléchargement en arrière-plan du seul binaire mis à jour, **sans assistant de réinstallation** : appliquez immédiatement via le bouton *Redémarrer* ou automatiquement à la fermeture de l'application.

---

## Raccourcis clavier

| Touche | Action |
| :--- | :--- |
| `F` / Double-clic | Basculer en plein écran |
| `Esc` | Fermer le panneau ou quitter le plein écran |
| `M` | Couper / réactiver le son |
| `+` / `-` | Ajuster le volume (±5%) |
| `S` | Capture d'écran PNG (disque + presse-papiers) |
| `T` | Épingler / masquer automatiquement le HUD télémétrie |
| `P` | Toujours au premier plan |
| `R` | Reconnecter le flux vidéo |
| `H` | Afficher / masquer l'interface |

---

## Compilation depuis les sources

### Windows (MSVC)

```powershell
cargo build --release
```

### Linux (Debian / Ubuntu)

```bash
sudo apt install build-essential pkg-config libasound2-dev libclang-dev
cargo build --release
```

### Générer les installeurs (`.exe` NSIS & `.deb`) depuis Linux

```bash
sudo apt install gcc-mingw-w64-x86-64 nsis
rustup target add x86_64-pc-windows-gnu
cargo build --release
cargo build --release --target x86_64-pc-windows-gnu
./packaging/build-installers.sh
```

Les installeurs sont générés dans `dist/` (`CamLinkPlayer-Setup-2.0.0.exe` et `camlink-player_2.0.0_amd64.deb`).

---

## Licence

[ISC](LICENSE) — © ADTCyan
