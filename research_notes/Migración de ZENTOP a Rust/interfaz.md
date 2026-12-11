# Interfaz nativa y conservación de temas

## ¿Qué stack conserva mejor el aspecto y las interacciones?

### Takeaway

Para el primer lanzamiento en Rust conviene GTK 3.24 mediante el crate oficial `gtk` 0.19.0 de `gtk3-rs`, con GDK, GLib, Pango y Cairo de las series compatibles. Las doce hojas CSS y las cuatro variantes de Inter se reutilizan con el mismo árbol de widgets, clases y jerarquía visual. Es una recomendación de fidelidad y riesgo de migración, con comprobación por capturas todavía pendiente. [Release gtk3-rs](https://github.com/gtk-rs/gtk3-rs/releases/tag/0.19.0)

### Cited Findings

- El upstream de gtk3-rs se reactivó tras el abandono anunciado en 2024. Brian Tarricone anunció que asumía el mantenimiento el 13 de agosto de 2026 y publicó 0.19.0 el 8 de septiembre. La edición anterior 0.18.2 se sigue describiendo como «unmaintained». El nuevo tag tiene firma verificada y está disponible en crates.io. [Anuncio histórico](https://gtk-rs.org/blog/2024/06/01/new-release.html) · [Confirmación del mantenedor](https://github.com/tauri-apps/tauri/issues/12564) · [Release](https://github.com/gtk-rs/gtk3-rs/releases/tag/0.19.0) · [Crate 0.19.0](https://docs.rs/crate/gtk/0.19.0) · [Crate 0.18.2](https://docs.rs/crate/gtk/0.18.2)
- El stack candidato usa `gtk`, `gdk` 0.19 con `glib`, `gio`, `pango`, `cairo-rs`, `gdk-pixbuf` y `pangocairo` 0.22 según el componente. El tag fija Rust mínimo 1.92. El feature `v3_24` de gtk-sys pide GTK 3.24 en pkg-config y los features por patch requieren versiones superiores. Elegir solo los features necesarios y compilar contra la distro mínima soportada. [Manifiesto 0.19.0](https://github.com/gtk-rs/gtk3-rs/blob/0.19.0/Cargo.toml) · [Manifiesto gtk-sys](https://github.com/gtk-rs/gtk3-rs/blob/0.19.0/gtk/sys/Cargo.toml) · [Dependencias publicadas](https://docs.rs/crate/gtk/0.19.0) · [PangoCairo 0.22](https://gtk-rs.org/gtk-rs-core/stable/latest/docs/pangocairo/functions/fn.show_layout.html)
- GTK nativo y bindings tienen ciclos separados. GTK 3.24.52 (marzo de 2026) limita las nuevas entregas a correcciones importantes y estima la siguiente versión en marzo de 2027. El relanzamiento de los bindings reduce el riesgo inmediato de dependencias antiguas, pero no garantiza ritmo futuro. [NEWS GTK 3.24.52](https://download.gnome.org/sources/gtk/3.24/gtk-3.24.52.news) · [Release gtk3-rs](https://github.com/gtk-rs/gtk3-rs/releases/tag/0.19.0)

### Inferences

- Si se conservan la jerarquía de GTK, los nombres y clases CSS, los estados, las métricas de texto y las rutas de importación (Upgraded importa Performance), el CSS actual es reutilizable. La misma paleta y tipografía no bastarían para conservar espaciado, menús, orden de foco o selección si se reestructura la interfaz. [Temas de ZENTOP](/home/cslov3r/Desktop/zentop/themes/upgraded/default.css:7) · [CssProvider GTK3](https://docs.gtk.org/gtk3/class.CssProvider.html)
- Recomiendo un límite entre módulos de dominio Linux y GUI sin dependencias GTK en los primeros. Facilita comparar los resultados Vala/Rust hoy y cambiar toolkit aparte mañana. Un fallback razonable si falta un método es una envoltura acotada con `gtk::ffi` o un parche del binding. Vincular todas las llamadas a GTK mediante ABI C de forma manual duplica los wrappers de propiedad, señales y vida útil ya disponibles. Mantener Vala temporalmente puede servir para comparar durante la transición, pero dejar una GUI Vala permanente incumpliría el objetivo de trasladar toda la app a Rust. [Estructura gtk3-rs](https://github.com/gtk-rs/gtk3-rs#development) · [Interop de Vala](https://docs.vala.dev/guides/interop-with-c.html)

### Gaps

- Falta compilar una prueba de concepto y comparar los PNG del mismo entorno, resolución, escala, fuente, backend gráfico y contenido. Confirmar navegación por teclado, contraste y foco, hover, selección, barras, variantes animadas y rutas de carga tanto en checkout como instalación.

## ¿Están disponibles los mecanismos críticos del render actual?

### Takeaway

Las APIs centrales tienen equivalentes en gtk3-rs 0.19. La prueba de mayor valor, cuando se autorice, es portar la tabla de procesos y su renderizador personalizado antes de extender la solución al resto de tablas. [Subclases gtk3-rs 0.19](https://gtk-rs.org/gtk3-rs/stable/latest/docs/gtk/subclass/index.html)

### Cited Findings

- `TreeView`, `ListStore`, `TreeStore` y los modelos de filtro/orden son el mismo modelo de GTK3 y existen en los bindings. `CellRendererImpl` expone `request_mode`, `preferred_width`, `preferred_height` y `render` con contexto Cairo. Permite trasladar el `TableText` de ZENTOP, que conserva layouts Pango por texto y peso, además del pintado de selección y el pin. `pangocairo::functions::show_layout` pinta el mismo tipo de layout. [TreeView](https://gtk-rs.org/gtk3-rs/stable/latest/docs/gtk/struct.TreeView.html) · [Subclases](https://gtk-rs.org/gtk3-rs/stable/latest/docs/gtk/subclass/index.html) · [CellRendererImpl 0.19](https://github.com/gtk-rs/gtk3-rs/blob/0.19.0/gtk/src/subclass/cell_renderer.rs#L24) · [PangoCairo](https://gtk-rs.org/gtk-rs-core/stable/latest/docs/pangocairo/functions/fn.show_layout.html) · [TableText actual](/home/cslov3r/Desktop/zentop/src/table_text.vala:32)
- `WidgetExt::connect_draw` recibe el contexto Cairo y `connect_window_state_event` ofrece el estado de ventana. Permite conservar trazados de gráficas, donut y treemap, y el tratamiento de minimización con el temporizador retirado y rearmado al restaurar. Las gráficas con estado pueden usar una subclase de `DrawingArea`. [Dibujo](https://gtk-rs.org/gtk3-rs/stable/latest/docs/gtk/prelude/trait.WidgetExt.html#method.connect_draw) · [Estado](https://gtk-rs.org/gtk3-rs/stable/latest/docs/gtk/prelude/trait.WidgetExt.html#method.connect_window_state_event) · [Planificador actual](/home/cslov3r/Desktop/zentop/src/window.vala:49)
- `CssProvider` conserva carga por archivo y proveedor de pantalla GTK3. `FcConfigAppFontAddDir` registra fuentes de aplicación. Es un caso apropiado para una llamada FFI estrecha si no se adopta un wrapper seguro. Usar Fontconfig antes de que GTK/Pango resuelvan fuentes, tal como el arranque actual. [GTK3 CssProvider](https://docs.gtk.org/gtk3/class.CssProvider.html) · [Fontconfig](https://fontconfig.pages.freedesktop.org/fontconfig/fontconfig-devel/#FcConfigAppFontAddDir) · [Registro actual](/home/cslov3r/Desktop/zentop/src/theme.vala:105)

### Inferences

- Conservar ventana y todos los objetos GTK en el hilo principal. Los hilos de recolección pueden publicar solo estructuras Rust de datos y el bucle de GLib recibirlas. Se preserva la ventaja del escaneo fuera de GUI sin transferir referencias GTK entre hilos. [Threading gtk3-rs](https://docs.rs/crate/gtk/0.19.0)
- Mantener el orden relativo de CSS, los roles cromáticos y los estados seleccionado, idle, hot, pin, color personalizado. Portar el renderizador y medir primero evita sustituir el camino optimizado por reconstrucciones de celdas o reshaping de texto. [TableText](/home/cslov3r/Desktop/zentop/src/table_text.vala:1) · [Actualización de lista](/home/cslov3r/Desktop/zentop/src/tab_processes.vala:346)
- Vala ya genera C nativo y el stack gráfico sería el mismo. Los beneficios de CPU/RAM en Rust quedan sujetos a medir tasas de refresco, dibujo, asignaciones y syscalls. [Vala](https://vala.dev/about/)

### Gaps

- La presencia de los bindings no demuestra paridad visual o de rendimiento. Hay que medir interacción con listas largas, navegación, gestos, animaciones y minimizar/restaurar tanto en X11 como en Wayland en escritorios objetivo, donde las notificaciones de estado dependen del compositor.

## ¿Qué aporta GTK4 y qué se perdería en una reescritura visual?

### Takeaway

GTK4 tiene un ecosistema Rust activo y modelos modernos de lista. Adoptarlo en la primera migración combinaría dos cambios de riesgo visual y rendimiento. Puede evaluarse en una fase separada después de conseguir paridad con GTK3. [Bindings de GTK4](https://docs.rs/crate/gtk4/latest) · [Guía GTK3 a GTK4](https://docs.gtk.org/gtk4/migrating-3to4.html)

### Cited Findings

- GTK4 reemplaza el sistema de dibujo `Widget::draw` por snapshots y nodos de render. Cairo puede seguir usándose dentro de un snapshot, pero requiere adaptar los widgets. Cambian `GdkScreen`, el estado de minimización, gestos, el proveedor CSS y las consultas de estilo. `GtkMenu` y `GtkMenuItem` desaparecen y `GtkDialog::run` requiere un flujo con señales. [Guía oficial de migración](https://docs.gtk.org/gtk4/migrating-3to4.html)
- `GtkTreeView` sigue disponible en GTK4, deprecado desde 4.10. `ColumnView`, `TreeListModel`, `TreeExpander` y factories representan la ruta moderna, con selección y vinculación de filas distintas. Reutilizar solo el nombre del widget antiguo no evita adaptar CSS, dibujo y menús. [GtkTreeView GTK4](https://docs.gtk.org/gtk4/class.TreeView.html) · [Listas GTK4](https://docs.gtk.org/gtk4/section-list-widget.html)
- Tauri usa una WebView para renderizar el frontend. egui especifica estilo y fuentes mediante APIs de su propio toolkit. Son opciones válidas para otros objetivos, pero exigirían recrear la experiencia de widgets, el CSS GTK, los menús y las tablas de ZENTOP. [Arquitectura Tauri](https://v2.tauri.app/concept/architecture/) · [Estilos de egui](https://docs.rs/egui/latest/egui/style/struct.Style.html) · [Tema de ZENTOP](/home/cslov3r/Desktop/zentop/themes/default.css:133)

### Inferences

- La mejor combinación para este encargo es Rust + GTK3 con una capa gráfica bien delimitada. GTK4 es una opción real si en un ciclo posterior se acepta adaptar estilos, portabilidad y tablas con otra matriz de validación. No se dispone de mediciones de estas alternativas sobre ZENTOP.

### Gaps

- No se sabe qué versión mínima de Mint/Ubuntu, otros entornos y arquitecturas desea soportar el usuario. La decisión del mínimo de GTK y GLib debe comprobarse con la matriz de distribución antes de fijar features o toolchain.
