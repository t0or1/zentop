# Port de ZENTOP a Rust

El port se comparó módulo por módulo con la versión Vala archivada, incluidos los CSS Performance y Upgraded. GTK 3.24, Cairo, Pango e Inter son la base visual.

## Orden

- [x] `version` y entrada CLI: salida exacta de `--version` y `-v`.
- [x] `native`: ruta de ejecutable, máscaras de afinidad y permisos del kernel.
- [x] `proc_reader`: lectura posicional, descriptores persistentes, cursor y límites.
- [x] `config`: lectura y escritura cruzadas con Vala, JSON inválido y preservación de claves ajenas.
- [x] `resources_data`: CPU total y por núcleo, RAM, swap, red y frecuencias con las mismas entradas que Vala.
- [x] `theme`: catálogo, 228 roles de color en las 12 variantes y métricas de Inter comparadas con Vala.
- [x] `filesystems_data`: montajes, bloques asignados, enlaces duros y cancelación comparados con Vala.
- [x] `scan_cache`: compatibilidad JSON de ida y vuelta, límites y antigüedad.
- [x] `process_scan`: campos del proceso, deltas, lectura cada tres ciclos, descriptores y reutilización de PID.
- [x] `process_feed`: un hilo compartido, agrupación de solicitudes y entrega a GLib.
- [x] `hw_info`: identidad y descripciones de CPU, placa, RAM, swap, red y dispositivos PCI y USB.
- [x] `sensors_data`: descubrimiento, estadísticas, permisos, RAPL y NVML comprobados con datos controlados.
- [x] `util`: formato localizado, contraste, encabezados, números tabulares, transiciones y diálogo comparados con Vala.
- [x] `table_text`: dimensiones y píxeles comparados con Vala en diez casos, con pruebas del límite de la caché y del cambio de fuente.
- [x] `graphs`: 18 imágenes comparadas con Vala, historial, reparto del treemap y transiciones GTK.
- [x] `widgets`: leyendas y barras comparadas con Vala en seis escenas y dos locales, con pruebas de transiciones GTK.
- [x] `process_actions`: menú y diálogos comparados con Vala, señales y afinidad sobre procesos auxiliares y preferencias aisladas.
- [x] `tab_processes`: lista y árbol comparados píxel por píxel con Vala, filtros, selección por PID, escrituras por fila y menú contextual.
- [x] `tab_pie`: captura idéntica a Vala, ranking, nombres repetidos y agrupación de consumos menores.
- [x] `tab_sensors`: seis capturas idénticas a Vala, valores, tooltips y estados sin lecturas.
- [x] `tab_resources`: dos capturas idénticas a Vala, carga diferida y cadencia de CPU, memoria y sensores.
- [x] `tab_filesystems`: capturas de treemap y pie idénticas a Vala, selección, caché, cancelación y errores de escaneo.
- [x] `tab_themes`: ocho capturas idénticas a Vala, grupo único y señales de selección.
- [x] `window` integra las cinco pestañas, la carga diferida, la cadencia, la pausa, la minimización y la persistencia. Las doce capturas de la ventana en Themes coincidieron píxel por píxel con Vala tras estabilizar el diseño.
- [x] `main` arranca GTK y acepta las opciones de CLI. El binario release abre la ventana, reutiliza la instancia por D-Bus y termina al cerrarla.

## Ejecutar

Ejecutá este comando desde la carpeta del port.

```bash
cargo run --release --locked
```

El binario usa los CSS y las fuentes del proyecto. Comparte el identificador de aplicación y los archivos de preferencias con la versión Vala. Cerrá la ventana de Vala antes de probar el binario Rust en la misma sesión.

## Instalar en el menú

Cerrá cualquier ventana de ZENTOP y ejecutá `bash install.sh` desde la raíz del repositorio o desde el paquete extraído. El instalador incluye los temas y las fuentes, y actualiza `zentop.desktop` y `~/.local/bin/zentop` para tu usuario. La entrada conserva su identificador y la app sigue usando las preferencias existentes.

## Memoria gráfica

**Resources → GPU Memory** muestra el uso y el historial por GPU. Si el controlador informa la capacidad, la página también muestra el porcentaje, la memoria libre y el pico. La reserva de NVIDIA aparece cuando NVML la informa. En AMD, el presupuesto GTT se muestra bajo GPU RAM.

**Processes → GPU Memory** habilita las columnas ordenables de VRAM y GPU RAM y agrega esas lecturas a Properties. Cuando aparece un guion, la app carece de una lectura para ese campo. Las cifras de los clientes DRM visibles son estimaciones y dependen de los permisos que el sistema concede al usuario. La lectura se ejecuta en segundo plano y se activa al abrir la página de GPU o habilitar sus columnas.

## Verificación

La versión 0.101.0 pasó 96 pruebas con `cargo test --locked --release -- --include-ignored` bajo X11. También pasaron `cargo fmt --all --check` y `cargo clippy --locked --all-targets -- -D warnings`. El paquete precompilado se verificó instalándolo en un perfil aislado, abriéndolo desde el menú y desinstalándolo con la configuración preservada.

## Rendimiento

Comparé los binarios optimizados en este equipo con Weston/Xwayland y el estilo Default Performance. Tras un arranque de calentamiento, medí ocho segundos por vista. La CPU está expresada como porcentaje de un núcleo y la memoria es proporcional (PSS).

| Vista | CPU Vala | CPU Rust | PSS Vala | PSS Rust |
| --- | ---: | ---: | ---: | ---: |
| Processes | 0,75 % | 0,75 % | 17,3 MiB | 17,5 MiB |
| Resources | 0,12 % | 0,12 % | 18,6 MiB | 18,8 MiB |
| Pie Graph | 0,12 % | 0,25 % | 18,8 MiB | 19,0 MiB |

En dos rondas de diez segundos con Performance, la mediana de CPU de Pie Graph fue de 0,25 % en Vala y 0,15 % en Rust. En una muestra de diez segundos con Upgraded, Resources consumió 2,0 % en Vala y 1,9 % en Rust, y Pie Graph consumió 0,8 % en ambos.

En 32 cambios entre File Systems y Themes, la mediana del primer cambio de píxeles fue de 9,9 ms en Vala y 9,2 ms en Rust con Performance, y de 25,5 ms y 25,9 ms con Upgraded. La transición Upgraded mostró una mediana de once cuadros en ambos binarios. Las diferencias quedaron dentro del intervalo de muestreo de 2 ms en Xwayland.

Los escáneres devolvieron las mismas doce entradas y tamaños en un árbol de 61.502 archivos en ext4 con cuatro hilos y caché caliente. La mediana de la diferencia emparejada Rust menos Vala fue de +0,93 ms en 80 parejas y de −1,45 ms en 72 parejas de una segunda ronda.

### Optimización del port Rust

| Operación | Antes | Después |
| --- | ---: | ---: |
| Actualizar el árbol de 800 procesos con cambios de orden | 21,84 ms | 0,49 ms |
| Redibujar un treemap de 21 elementos en Performance | 1,46 ms | 0,43 ms |
| Redibujar el mismo treemap en Upgraded | 3,67 ms | 1,52 ms |
| Guardar una caché de discos de 18.000 entradas | 83,57 ms | 8,88 ms |
| Actualizar Power con seis sensores y cuatro núcleos | 65,1 µs | 34,1 µs |

Las cifras son medianas de pruebas controladas con compilaciones optimizadas. El árbol recibió 120 muestras con cinco cambios por muestra. Los redibujos del treemap conservaron los píxeles en ambos estilos. La página Power evitó las 80 lecturas de frecuencia de los núcleos durante 20 actualizaciones y emitió 120 señales de cambio de fila, frente a 360 antes.

En dos rondas de ocho segundos por vista con datos del sistema en Weston/Xwayland, General mantuvo una mediana de CPU de 0,21 % de un núcleo. La lista plana varió entre 0,60 y 0,97 % antes y entre 0,91 y 1,17 % después.
