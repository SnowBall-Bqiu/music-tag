# Riffden

![Riffden signature](riffden-wordmark.png)

**Riffden** /ˈrɪf.den/ combines **riff**, a musical phrase, with **den**, a personal place for a collection. It names a local music metadata and lyric editor: a place to put each track's details in order.

The mark combines a capital **R**, an index-tab silhouette and a record-groove arc. The folded diagonal forms the R's leg. Thick strokes and open counters keep the shape readable at application-icon sizes.

| Role | Color |
|---|---|
| Ink | `#111D24` |
| Mint | `#72E7D0` |
| Ice | `#7CCDF3` |
| Wordmark | `#F1F6F5` |

## Assets

- [Icon master](riffden-icon-master.png): original generated PNG, 1254 × 1254, with transparent exterior corners.
- [Brand signature](riffden-wordmark.png): horizontal icon and wordmark on an ink background, 1536 × 1024.
- [Application PNG](../../apps/MusicTag.WinUI/Assets/Riffden.png): 512 × 512 with alpha, used in the WinUI header.
- [Windows icon](../../apps/MusicTag.WinUI/Assets/Riffden.ico): PNG frames at 16, 20, 24, 32, 40, 48, 64, 128 and 256 pixels, used by the executable, windows and notification area.

Keep the mark's proportions, clear space and colors. Use the supplied dark tile on both light and dark surfaces. Use live application text for the header wordmark; the generated signature is a presentation asset.

The master and signature were generated using the built-in image generation tool. [PROMPTS.md](PROMPTS.md) records the final prompts. Size and ICO exports are mechanical conversions; the master is preserved unchanged. Regenerate application exports on Windows with:

```powershell
./scripts/export-brand-icon.ps1
```

The displayed product name is Riffden. Existing project, executable, ABI and data-file identifiers retain their MusicTag names for compatibility, including `MusicTag.WinUI.exe`, `MusicTag.settings.json` and `MusicTag.db`. References to the legacy MusicTag import source remain accurate.
