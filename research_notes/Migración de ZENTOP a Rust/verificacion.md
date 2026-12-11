# Verificación, migración y distribución

## ¿Cómo demostrar que el port rinde igual o mejor?

### Takeaway
Primero medir la versión Vala exacta del árbol actual en cada equipo. El cambio de lenguaje no garantiza velocidad: la aceptación debe cubrir trabajo de kernel, GTK/Pango/Cairo, memoria y tiempo de cuadro del juego, con idéntico ritmo de muestreo y ambos perfiles de tema.

### Cited Findings
- README publica una muestra de 25 s con unos 380 procesos. Processes ~0,5% de un núcleo y 39 MB, Resources 0,12% y 40 MB, Pie Graph ~0,25% y 39 MB, minimizada 0% y 39 MB. Son datos históricos; la revisión actual no los reprodujo. [README](/home/cslov3r/Desktop/zentop/README.md:81)
- El changelog da cifras distintas para Upgraded: Resources ~1,5% frente a ~0,1%, Pie ~0,9% frente a ~0,3%. Hay un solo timer principal de 1 s, procesos/pie cada 2 s y montajes cada 5 s. Al minimizar se elimina el timer, pero un escaneo manual de disco sigue salvo cancelación explícita o cierre. La animación pone un límite nominal de redibujado de ~30 fps. [Cambios](/home/cslov3r/Desktop/zentop/CHANGELOG.md:9) · [Planificador](/home/cslov3r/Desktop/zentop/src/window.vala:49) · [Cadencias](/home/cslov3r/Desktop/zentop/src/window.vala:173) · [Escaneo](/home/cslov3r/Desktop/zentop/src/tab_filesystems.vala:231) · [Animación](/home/cslov3r/Desktop/zentop/src/graphs.vala:18)
- perf stat cuenta task-clock, context-switches y otros eventos; modo por proceso agrega sus hilos. pidstat mide CPU, memoria y E/S, y smaps_rollup agrega métricas como RSS y PSS de los mapeos del proceso. MangoHud registra métricas de FPS y tiempos de cuadro y permite configurar los percentiles reportados. [Tutorial perf](https://perfwiki.github.io/main/tutorial/) · [sysstat](https://github.com/sysstat/sysstat) · [Kernel proc](https://www.kernel.org/doc/html/latest/filesystems/proc.html) · [MangoHud](https://github.com/flightlessmango/MangoHud#fps-logging)

### Inferences
- Protocolo propuesto para las dos máquinas de destino: mismos drivers, sesión, resolución, perfil energético, datos/carga y número de procesos, mismo tema y variante, ambos binarios optimizados. Alternar corridas y separar arranque de estado caliente. Tras 30 s de estabilización por vista, capturar 5 corridas de 120 s, medianas y dispersión. Incluir Processes plano/árbol con reordenamiento, filtros, Resources general/consumo/temperaturas, Pie, Filesystems inactivo y escaneando, Themes y minimizado sin escaneo. Prueba de estrés de miles de procesos y sesión de varias horas para detectar crecimiento sostenido de RSS/PSS o FD.
- Métricas: CPU de un núcleo = 100 × task-clock / tiempo transcurrido, RSS/PSS, cambios de contexto (indicador, no equivalente a wake-ups), latencia de actualización, arranque y cambio de pestaña, escaneo y cancelación. Separar escaneo con caché fría y caliente bajo condiciones comparables, con tamaño, número de entradas y sistema de archivos fijos. Si perf está restringido, usar pidstat y muestras espaciadas de smaps_rollup. Medir sólo una app por corrida para evitar que se muestreen entre sí.
- Criterios de salida propuestos: ninguna regresión reproducible fuera de la variación de la referencia por vista y variante, sin trabajo periódico propio al minimizar en reposo, sin bloqueos al escanear y sin crecimiento continuo. Escenarios de juego con mismo replay/preset, runs alternados sin monitor / Vala / Rust, misma configuración MangoHud, comparar mediana y p95/p99 de frametime y picos, no sólo promedio de FPS. Definir umbrales numéricos cuando se conozca el ruido; publicar ambos conjuntos de resultados. Una cifra histórica no es una garantía ni un umbral universal.

### Gaps
- No se midió el hardware real ni se verificó versión exacta de Mint, compositor, disco, driver o carga de juego. El README no documenta el procedimiento completo ni el tipo exacto de medición de RAM. CachyOS/Arch figura como destino en README; confirmar instalaciones de prueba y versión mínima al arrancar.

## ¿Cuál es el orden y qué demuestra paridad?

### Takeaway
Migrar por flujos completos y comparar con un binario Vala de referencia desde la primera pestaña. Mantener activos idénticos y aislar la comparación de valores volátiles del sistema.

### Cited Findings
- La personalización visual depende de los widgets GTK3, renderer de texto custom con caché Pango por texto/peso y color por tema, gráficas Cairo y CSS. El tema Upgraded importa el Performance correspondiente. [Renderer](/home/cslov3r/Desktop/zentop/src/table_text.vala:1) · [Dibujo](/home/cslov3r/Desktop/zentop/src/graphs.vala:1) · [CSS Upgraded](/home/cslov3r/Desktop/zentop/themes/upgraded/default.css:7)
- GTK3 captura píxeles de GdkWindow, con regiones ocultas/fuera de pantalla indefinidas. Xvfb da una pantalla X11 virtual de resolución fija. GTK advierte que iconificar depende del gestor de ventanas y se observa por window-state-event. [GDK captura](https://docs.gtk.org/gdk3/func.pixbuf_get_from_window.html) · [Xvfb](https://manpages.debian.org/bookworm/xvfb/Xvfb.1.en.html) · [GTK iconify](https://docs.gtk.org/gtk3/method.Window.iconify.html)

### Inferences
- Orden sugerido cuando se autorice: (1) congelar referencia, contrato de datos/config y capturas; (2) banco de fixtures y primer corte vertical de Processes con cabecera, CSS/Inter, renderer y worker; comprobar aquí la decisión GTK3 y el presupuesto; (3) terminar acciones y Pie reutilizando la misma captura, luego Resources y sensores, luego File Systems y caché/cancelación; (4) completar paridad de los 12 perfiles visuales, medir, probar el paquete y sustituir la versión sólo tras pasar los criterios. Mantener Vala como referencia hasta entonces. Probar Rust por separado y con almacenamiento de prueba aislado; ambas apps comparten ID/prefs en su distribución normal.
- Capturas de referencia con muestras fijas, misma versión GTK/Pango, fuentes, iconos, DPI/escala, resolución y estados. Cubrir 12 variantes, normal/foco/selección, gris/activo/hot, árbol abierto, menú, diálogos, gráficos y fases definidas de animación. Comparación por regiones con tolerancia acordada para antialiasing y revisión humana. CI Xvfb para captura, con WM si se quiere minimizar. Validar también en sesiones reales de X11/Wayland disponibles y escalas 1×/2×.
- Matriz funcional: comparar con fixtures de proc/sys/archivos a igual instante; permitir tolerancia sólo para valores live/redondeos. PIDs con reutilización y E/S inaccesible, acciones contra procesos de prueba propios, no procesos reales del usuario, sensores presentes/ausentes/sin permiso y ciclos RAPL, NVIDIA con/sin biblioteca, rutas con espacios, enlaces duros, cancelación y resultados persistidos. Verificar read-write-read de JSON real anonimizado, incluidos campos desconocidos, temas/fijados/colores/caché, y actualizar desde Vala y volver a Vala. Menús, teclado y foco merecen verificación real incluso cuando la captura coincide.

### Gaps
- La paridad se verifica por distro contra su propia referencia; pueden cambiar iconos, font rasterization o el WM entre equipos. Pruebas deterministas dependen de disponer de capturas/muestras equivalentes; hoy son una propuesta, no una medición.

## ¿Cómo distribuir y mantener compatibilidad?

### Takeaway
Retener el paquete nativo y su instalación por usuario como primer destino, construyendo contra el mínimo de sistema probado. Evaluar LTO o flags especiales después de tener evidencia de coste real.

### Cited Findings
- La entrega actual es tar.gz por arquitectura y SHA256, con themes, fonts, licencia y script. Instalación usa XDG_DATA_HOME y lanzador .desktop, symlink en ~/.local/bin y RAPL opcional vía grupo/udev. Configuración en ~/.config/system-monitor-pp y caché en XDG_CACHE_HOME/zentop. [Release](/home/cslov3r/Desktop/zentop/release.sh:6) · [Instalador](/home/cslov3r/Desktop/zentop/install.sh:10) · [Configuración](/home/cslov3r/Desktop/zentop/src/config.vala:1) · [Caché](/home/cslov3r/Desktop/zentop/src/scan_cache.vala:1)
- Ubuntu Noble publica libgtk-3-dev y libgtk-3-0t64; Arch publica gtk3. Cargo release optimiza, LTO es configurable, --locked exige resolución de Cargo.lock. Flatpak reserva /proc ante la opción --filesystem y restringe partes de /sys/ y otras rutas; su diseño parte de aislar el host. [Ubuntu dev](https://packages.ubuntu.com/noble/libgtk-3-dev) · [Ubuntu runtime](https://packages.ubuntu.com/noble/libgtk-3-0t64) · [Arch gtk3](https://archlinux.org/packages/extra/x86_64/gtk3/) · [Cargo profiles](https://doc.rust-lang.org/cargo/reference/profiles.html) · [Cargo locked](https://doc.rust-lang.org/cargo/commands/cargo-build.html#manifest-options) · [Flatpak](https://docs.flatpak.org/en/latest/sandbox-permissions.html#reserved-paths)

### Inferences
- En CI, Cargo.lock versionado y cargo build --locked --release con toolchain fijado, mismo objetivo GNU portable que se desea distribuir, sin target-cpu=native; construir en la base más antigua que se quiera admitir y controlar símbolos y bibliotecas GTK/GLib/glibc. Verificar el binario y no sólo el cargo check en instalaciones limpias de Mint y CachyOS. Mantener --version, el lanzador, el directorio de activos relativo al binario, instalación/desinstalación sin root y dependencia opcional de NVML. Si libgee y json-glib dejan de estar enlazadas, quitar del requisito tras inspeccionar dependencias reales. Preferir paquete nativo para no convertir paridad con /proc, sensores, montajes y acciones del host en un proyecto adicional de sandbox.
- Probar instalación, actualización y desinstalación con home temporal y una instalación Vala existente. Comprobar las 12 hojas CSS y archivos Inter/OFL, e identificar permisos opcionales de RAPL por separado. Builds con símbolos para perfilado y artefacto de entrega optimizado/strip si la comparación valida.

### Gaps
- Falta fijar la versión mínima de las distros y si se distribuirán arquitecturas aparte de x86_64; el soporte de targets de rustc por sí solo no asegura las dependencias nativas de la aplicación. [Rustc Platform Support](https://doc.rust-lang.org/rustc/platform-support.html)
