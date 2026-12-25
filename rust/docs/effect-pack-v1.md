# Open Camera effect pack, version 1

An effect pack is a UTF-8 JSON document. It contains metadata and bounded settings only. It cannot contain executable scripts or opaque model data.

```json
{
  "format_version": 1,
  "id": "studio-basics",
  "name": "Studio basics",
  "author": "Camera Workbench",
  "effects": [
    {
      "id": "soft-warmth",
      "name": "Soft warmth",
      "description": "A little more color and contrast.",
      "category": "Portrait",
      "settings": {
        "brightness": 0.02,
        "contrast": 1.08,
        "saturation": 1.12,
        "mirror": false,
        "monochrome": false
      }
    }
  ]
}
```

`category` is optional; packs without it appear under `Looks`. The bundled starter pack has 48 original color looks in six categories. These are color adjustments, not face-tracked AR lenses.

Limits: 256 KiB per file, 100 effects per pack, lowercase ASCII identifiers containing digits or hyphens (maximum 48 bytes), nonempty text fields, and bounded finite effect values. Unknown JSON fields are rejected. A pack contains no executable code, external URLs, or bundled image/model files.
