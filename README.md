# LamTools

**LamTools** (`v. omega 01`, desarrollado por **JoseIce**) es una utilidad ligera de captura de pantalla, anotación in-place, selector de color y reconocimiento óptico de caracteres (OCR) para **Windows 11**, construida en **Rust** + **Slint** con renderizado por software (`renderer-software`) para mantener un consumo mínimo de memoria en reposo (~6.9 MB de memoria privada).

---

## Características principales

### 1. Menú compacto estilo Windows 8 (Cuadrícula 4×2 + Carpeta)
- **Acceso instantáneo**: vive en la bandeja del sistema y se abre con la tecla `Impr Pant` (o desde el icono de la bandeja).
- **Captura Rectangular** (bloque principal 2×2): selección libre rectangular con lupa de precisión 6× y retícula de coordenadas en tiempo real.
- **Carpeta `Tipos de Captura`** (estilo grupo de Windows 8/10, desplegable):
  - **Pantalla Completa**: captura directa del monitor activo y apertura inmediata en el editor.
  - **Captura de Ventana**: detección automática de la ventana bajo el cursor.
  - **Captura Libre**: trazado poligonal a mano alzada con sombreado exterior y recorte exacto al contorno.
  - **Captura Circular**: selección circular/elíptica con máscara alfa transparente (`alpha = 0` en el exterior).
  - **Captura XL (Deslizamiento)**: captura larga unidireccional controlada manualmente con la rueda del mouse (pausar/reanudar y finalizar con `Esc` o botón `Listo`).
- **Selector de Color**: lupa 6× con lectura en vivo y tarjeta interactiva para copiar en `HEX`, `RGB`, `RGBA`, `HSL`, `HSV`, `CMYK` y variaciones de tono.
- **OCR de Texto**: extracción de texto editable desde cualquier área de la pantalla mediante la API nativa `Windows.Media.Ocr`.
- **Temas e información**: selector desplegable de tema (**Claro**, **Oscuro** o **Sincronizado con el sistema**) e iconos `(i)` con tooltip descriptivo en cada herramienta.

### 2. Editor In-Place
- **Herramientas agrupadas estilo Photoshop**: clic normal activa la variante actual; clic derecho o clic en `◢` despliega el submenú y actualiza dinámicamente el icono principal:
  - **Flechas y líneas**: flecha simple, flecha doble, línea recta y flecha curva (con punto de control arrastrable para ajustar la curvatura).
  - **Formas**: cuadro sólido, cuadro discontinuo, esquinas redondas, elipse y nube de revisión (con opción de relleno con color de fondo).
- **Dibujo y privacidad**: lápiz, resaltador y herramienta de blur/pixelado.
- **Texto y Emojis**: creación directa sin texto por defecto, selector de fuente (`Segoe UI`, `Arial`, `Consolas`, `Cascadia Code`, `Times New Roman`, `Comic Sans MS`), tamaño, fondo, sombra, edición de textos existentes sin duplicar y acceso al panel de emojis de Windows (`Win + .`).
- **Color y grosor**: selector 2D (Saturación/Brillo + barra Hue + HEX editable), color frontal/secundario (`⇄` invertir y `D` restablecer) y control continuo de grosor (`1–30 px`).
- **Exportación**: deshacer (`Ctrl+Z` / botón), copiar imagen compuesta al portapapeles y guardar en `PNG`/`JPG` con nombre automático `YYYY-MM-DD_HH-MM-SS.png` en el monitor activo.

### 3. Arquitectura y optimización de memoria
- **Backend mínimo**: `slint` con `backend-winit` y `renderer-software` (sin Skia ni OpenGL/FemtoVG).
- **Liberación agresiva de RAM**: los buffers de captura, pila de deshacer, anotaciones e imágenes de Slint se liberan explícitamente (`drop` / `Image::default()`) al cerrar, cancelar, copiar o guardar.
- **Registro de fallos**: incluye `panic hook` que escribe cualquier error fatal en `crash.log` junto al ejecutable.

---

## Compilación desde el código fuente

### Requisitos
- **Windows 11 / Windows 10** (x64)
- **Rust** (`cargo` / `rustc`, edición 2024)

### Compilar en modo Release
```powershell
cargo build --release
```
El binario optimizado (`opt-level = "z"`, `lto = true`, `strip = true`) se genera en:
```text
target\release\lamtools.exe
```

---

## Licencia

Este proyecto se distribuye bajo la licencia gratuita y de código abierto **MIT**. Consulta el archivo [LICENSE](LICENSE) para más detalles.
