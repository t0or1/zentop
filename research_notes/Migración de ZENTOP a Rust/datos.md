# Backend Linux para ZENTOP

## Cómo conservar las métricas y su costo

### Takeaway

Trasladar los lectores específicos de Linux a Rust con descriptores persistentes, buffers de bytes reutilizados y una API interna de muestras. Usar un único worker de procesos compartido entre tabla y torta y mantener sus cadencias actuales.

### Cited Findings

- El lector actual conserva el descriptor y lee desde offset cero. La API estándar de Rust `std::os::unix::fs::FileExt::read_at` permite trasladar esa operación sobre un `File`. Linux documenta que el descriptor de un proceso terminado no se reasocia a un nuevo proceso con el mismo PID. [Lector actual](/home/cslov3r/Desktop/zentop/src/proc_reader.vala:27) · [Rust FileExt](https://doc.rust-lang.org/std/os/unix/fs/trait.FileExt.html#tymethod.read_at) · [Documentación de procfs del kernel](https://docs.kernel.org/filesystems/proc.html#process-specific-subdirectories)
- El escáner conserva inicio en ticks y contadores por PID, refresca E/S cada tercer escaneo y calcula CPU de proceso respecto a un núcleo lógico. El feed evita acumular pedidos y el temporizador de ventana decide cuándo refrescar. [Caché de procesos](/home/cslov3r/Desktop/zentop/src/process_scan.vala:144) · [Worker](/home/cslov3r/Desktop/zentop/src/process_feed.vala:16) · [Planificador](/home/cslov3r/Desktop/zentop/src/window.vala:175)
- `sysinfo` ofrece selección fina de campos, pero en Linux el modo general incluye hilos si no se deshabilita esa parte. `procfs` ofrece tipos y un descriptor al directorio, pero `Process::stat()` llama al lector que vuelve a abrir el archivo relativo al descriptor. Su API también permite abrirlo y conservar el `File` explícitamente. [sysinfo ProcessRefreshKind](https://docs.rs/sysinfo/latest/sysinfo/struct.ProcessRefreshKind.html) · [Implementación de procfs](https://docs.rs/procfs/latest/src/procfs/process/mod.rs.html#574-577) · [Lector relativo de procfs](https://docs.rs/procfs/latest/src/procfs/process/mod.rs.html#868-894)
- Preservar las fórmulas y convenciones de ZENTOP. En particular, RAM usada y porcentaje se calculan a partir de campos diferentes, y la tasa de red agrega también loopback. [Fórmulas de RAM y red](/home/cslov3r/Desktop/zentop/src/resources_data.vala:115)

### Inferences

- Usar `std` y `rustix` de base. Conservar muestreo monotónico (`Instant`), caché por (PID, inicio en ticks), manejo de permisos/descartes y entrega de snapshots sin cola acumulable. La UI consume snapshots en el contexto principal de GLib. `sysinfo` o `procfs` pueden servir de referencia y para pruebas diferenciales. Medir antes de decidir si reutilizar algún parser en ruta fría. [Instant](https://doc.rust-lang.org/std/time/struct.Instant.html) · [sysinfo](https://docs.rs/sysinfo/latest/sysinfo/struct.ProcessRefreshKind.html)

### Gaps

- No se ejecutaron pruebas Rust. Queda medir equivalencia de valores, latencia y costo de CPU en la máquina objetivo, con procesos efímeros, varios cientos de PIDs y restricciones de lectura.

## Cómo conservar controles, sensores y comportamiento de disco

### Takeaway

Una capa Linux pequeña apoyada en `rustix` cubre casi todas las llamadas nativas. Mantener adaptadores específicos de sensores, NVML opcional y el formato de datos existente.

### Cited Findings

- `rustix` proporciona señales, nice, límites de descriptores y pidfd en su módulo de procesos, afinidad en `thread` y `Dir`, `openat`, `statat` y `statvfs` en `fs`. El código Vala usa señales POSIX, prioridades y afinidad del hilo identificado por el PID de la fila. [rustix process](https://docs.rs/rustix/latest/rustix/process/index.html) · [rustix affinity](https://docs.rs/rustix/latest/rustix/thread/fn.sched_setaffinity.html) · [rustix fs](https://docs.rs/rustix/latest/rustix/fs/index.html) · [Acciones](/home/cslov3r/Desktop/zentop/src/process_actions.vala:23) · [Afinidad actual](/home/cslov3r/Desktop/zentop/src/native.vala:15)
- ZENTOP obtiene datos de hwmon, thermal zones, powercap/RAPL, baterías y NVML. Convierte unidades por fuente, calcula vatios por delta de energía y tiempo, y trata rollovers cuando conoce el rango. [Descubrimiento](/home/cslov3r/Desktop/zentop/src/sensors_data.vala:192) · [Conversión](/home/cslov3r/Desktop/zentop/src/sensors_data.vala:585) · [hwmon](https://docs.kernel.org/hwmon/sysfs-interface.html) · [thermal](https://docs.kernel.org/driver-api/thermal/sysfs-api.html) · [powercap](https://docs.kernel.org/power/powercap/powercap.html) · [baterías](https://docs.kernel.org/power/power_supply_class.html)
- `nvml-wrapper` carga la biblioteca dinámicamente. Su código usa `libnvidia-ml.so.1` en Linux, como el Vala, aunque el texto de una parte de su documentación omite el sufijo .1. Permite consultar temperatura y potencia por dispositivo. [Cargador actual](/home/cslov3r/Desktop/zentop/src/sensors_data.vala:381) · [Carga dinámica](https://docs.rs/nvml-wrapper/latest/nvml_wrapper/) · [Soname en el código](https://docs.rs/nvml-wrapper/latest/src/nvml_wrapper/lib.rs.html#158-162) · [Consultas NVML](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceQueries.html)
- El escaneo actual es relativo a descriptores, no sigue enlaces simbólicos, corta al cambiar de dispositivo, usa bloques asignados, deduplica enlaces duros por dispositivo/inodo y se puede cancelar. `walkdir` tiene controles de symlinks y filesystem, pero por sí solo no reproduce toda esa semántica. [Escáner actual](/home/cslov3r/Desktop/zentop/src/filesystems_data.vala:189) · [rustix Dir](https://docs.rs/rustix/latest/rustix/fs/struct.Dir.html) · [walkdir](https://docs.rs/walkdir/latest/walkdir/struct.WalkDir.html)
- Ajustes en `~/.config/system-monitor-pp/{process_config,app_config}.json`, caché en `$XDG_CACHE_HOME/zentop/disk_scans.json` o `~/.cache/zentop/disk_scans.json`. Se conservan claves desconocidas en app_config y solo se guardan escaneos completos. [Ajustes](/home/cslov3r/Desktop/zentop/src/config.vala:1) · [Caché](/home/cslov3r/Desktop/zentop/src/scan_cache.vala:1) · [serde_json Value](https://docs.rs/serde_json/latest/serde_json/value/index.html)

### Inferences

- Aislar syscalls en una capa chica y usar `libc` solo si hace falta para APIs ausentes, por ejemplo NSS con `getpwuid_r`. Tomar decisiones sobre PID reutilizado por separado de la paridad. Si se mejora ese punto, usar pidfd bajo demanda para señales, validar identidad antes de actuar, y distinguir que nice/afinidad siguen ligados a PID numérico. [getpwuid_r](https://docs.rs/libc/latest/libc/fn.getpwuid_r.html) · [pidfd_open](https://man7.org/linux/man-pages/man2/pidfd_open.2.html) · [pidfd_send_signal y reciclado](https://man7.org/linux/man-pages/man2/pidfd_send_signal.2.html#NOTES)
- Guardar JSON con `serde_json` y comprobar lectura cruzada Vala/Rust con fixtures reales anonimizados. Para reemplazo atómico, si se adopta, usar temporal en el directorio de destino y renombrado tras escritura; `NamedTempFile::persist` es una opción. Mantener archivos antiguos, claves desconocidas y restauración de la caché. [NamedTempFile](https://docs.rs/tempfile/latest/tempfile/struct.NamedTempFile.html#method.persist)
- Usar fixtures de proc/sys y discos con enlaces, archivos dispersos, permisos y montajes anidados. Repetir contra hardware AMD e Intel, batería con y sin sensores, RAPL legible y bloqueado, con y sin controlador NVIDIA. Pruebas de señales solo con procesos auxiliares lanzados por la propia prueba.

### Gaps

- Las versiones concretas de las dependencias se elegirían con el MSRV y las distros objetivo. No se verificó aquí compatibilidad con controladores NVIDIA antiguos, ni se fijó un kernel mínimo para decidir fallback de pidfd.
