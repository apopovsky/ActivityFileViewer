# Activity File Viewer (Rust)

Visor de escritorio nativo y ultrarrápido en Rust (`eframe`/`egui`) para archivos **FIT** y **GPX**, inspirado en [fitfileviewer.com](https://www.fitfileviewer.com/), con mapa interactivo, timeline sincronizado y soporte completo para campos estándar y extensiones.

Compatible de forma nativa con **Windows**, **macOS** (Apple Silicon e Intel) y **Linux**.

## Descarga e instalación

Descargá el instalador correspondiente a tu sistema operativo desde la página de [Releases](https://github.com/apopovsky/ActivityFileViewer/releases):

- **Windows (64-bit)**:
  - **Instalador**: `ActivityFileViewer-<versión>-windows-x86_64-setup.exe` (incluye accesos directos y asociación opcional de archivos `.fit` y `.gpx`, instalable sin permisos de administrador).
  - **Portable**: `ActivityFileViewer-<versión>-windows-x86_64-portable.zip`.
- **macOS (Universal — Apple Silicon & Intel)**:
  - `ActivityFileViewer-<versión>-macos-universal.dmg`: abrí el `.dmg` y arrastrá **Activity File Viewer** a la carpeta **Aplicaciones**.
  - *Nota*: al ser una app firmada ad-hoc (sin notarización de Apple), la primera vez puede requerir click derecho → **Abrir**, o ejecutar `xattr -cr "/Applications/Activity File Viewer.app"`.
- **Linux (64-bit)**:
  - **Debian / Ubuntu / Mint / Pop!_OS**: `sudo apt install ./ActivityFileViewer-<versión>-linux-amd64.deb`
  - **Portable**: `ActivityFileViewer-<versión>-linux-x86_64.tar.gz`

## Funcionalidades

- **Soporte FIT y GPX**:
  - **FIT**: Todos los tipos de mensajes (`record`, `session`, `lap`, `event`, `device_info`, `file_id`, `developer_data_id`, `field_description`, `hrv`, mensajes desconocidos, etc.), conversión automática de semicírculos a grados, y recuperación automática si hay errores de CRC.
  - **FIT Developer Fields**: Detecta y etiqueta automáticamente todos los Developer Fields (p. ej. `WPrimeJ`, `WPrimePct`, `CHOBalance`, `SweatRateMl`), los muestra en una pestaña dedicada y permite graficar cualquier Developer Field numérico en el Timeline.
  - **GPX (1.0 y 1.1)**: Trackpoints, Waypoints, Routepoints y Metadata, con cálculo automático de distancia acumulada (Haversine), velocidad y pendiente.
  - **GPX `<extensions>`**: Extrae recursivamente todas las extensiones (Garmin `TrackPointExtension`, potencia, temperatura, etiquetas personalizadas) y expone las numéricas en el Timeline.
- **Mapa interactivo (`walkers`)**:
  - Tiles de OpenStreetMap y OpenTopoMap.
  - Zoom directo con la rueda del mouse (centrado en el cursor).
  - Ruta coloreable por **Sólido**, **Velocidad**, **Frec. Cardíaca**, **Potencia** o **Elevación**.
  - Resaltado visual y centrado rápido sobre la sección seleccionada en el gráfico.
  - Click en cualquier punto del mapa para saltar inmediatamente al registro más cercano.
  - Opción para centrar ruta o seguir el punto seleccionado.
- **Timeline sincronizado (`egui_plot`)**:
  - Zoom horizontal directo con la rueda del mouse (y pan con click derecho + arrastrar).
  - **Selección de sección (click + arrastrar)**: marca un intervalo en el gráfico y calcula en tiempo real las estadísticas acotadas a esa sección (duración, distancia, velocidad med/máx, desnivel +/-, pendiente %, FC med/máx, potencia med/máx, cadencia, temperatura y extensiones activas), con botones para hacer zoom, centrar en el mapa, filtrar la tabla o exportar solo la sección.
  - **Múltiples métricas simultáneas** con normalización opcional (`0–100%`) y **suavizado (Moving Average)** configurable de forma individual por métrica o global.
  - Eje X por **Tiempo** o **Distancia**.
  - Marcadores de laps, cursor vertical sincronizado, click directo en el gráfico y slider rápido para navegar decenas de miles de registros a 60 FPS.
- **Tabla virtualizada (`egui_extras`)**:
  - Maneja cientos de miles de registros sin trabarse.
  - Filtros de columnas: `Todos`, `Normales`, `Extensiones`, búsqueda de columnas, búsqueda por valor y filtro `Solo sección`.
- **Exportación a múltiples formatos**:
  - Exportá la actividad completa o únicamente la sección seleccionada a **GPX 1.1** (con extensiones), **TCX** (Garmin Training Center XML), **CSV**, **GeoJSON** y **KML** (Google Earth).
- **Atajos y usabilidad**:
  - Arrastrar y soltar `.fit` / `.gpx` directo sobre la ventana, o pasar la ruta por línea de comandos (`activity-file-viewer ruta/al/archivo.fit`).
  - `Ctrl+O`: abrir archivo.
  - `←` / `→`: moverse de a 1 registro (`Shift+←` / `Shift+→`: ±10 registros).
  - Tema oscuro y claro.

## Compilar desde código fuente

```powershell
# Ejecutar en modo release (ultrarrápido)
cargo run --release

# O abrir un archivo directamente
.\target\release\activity-file-viewer.exe C:\ruta\actividad.fit

# Correr tests
cargo test
```

### Generar el instalador de Windows localmente

Requiere [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`):

```powershell
.\packaging\build-windows-installer.ps1
```

### Publicar un nuevo Release

Al crear y subir un tag con prefijo `v` (por ejemplo `v0.1.0`), GitHub Actions compila automáticamente los instaladores para Windows, macOS y Linux y publica el Release:

```bash
git tag v0.1.0
git push origin v0.1.0
```
