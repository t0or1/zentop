# ZENTOP para Windows x64 · versión preliminar

[Descargas para Windows 10 y 11 x64](https://github.com/t0or1/zentop/releases/latest)

- **ZENTOP-Portable-x64.exe** — Abrilo desde una carpeta con permisos de escritura. Extrae sus dependencias en una carpeta temporal que elimina al cerrar normalmente. Las preferencias quedan junto al EXE en `ZENTOP-data`.
- **ZENTOP-Setup-x64.msi** — Instalá la aplicación para todos los usuarios en Program Files y abrila desde Inicio. Windows puede solicitar permisos de administrador. Podés desinstalarla desde Configuración → Aplicaciones.
- **ZIP** — Extraé todo el archivo y ejecutá `ZENTOP\zentop.exe`. Conservá las DLL y subcarpetas junto al ejecutable.

Las tres opciones incluyen GTK y no requieren instalar Rust. Los paquetes de Windows todavía no tienen firma digital. La versión 0.101.5 mejora la navegación en ventanas pequeñas, el contraste de la búsqueda y la lectura de los gráficos de red. Conserva los doce temas de escritorio. La disponibilidad de sensores depende del hardware y del controlador.

Esta compilación experimental se preparó para pruebas con Wine 9. Usa los tiempos de CPU del sistema en lugar de enumerar contadores PDH al iniciar. Lee los registros de procesos aunque no estén alineados y usa FreeType para las fuentes. No hay mediciones inventadas ni controladores simulados incluidos.

## Qué vas a encontrar

- La misma interfaz de escritorio, con Processes, Resources, Pie Graph, File Systems, Themes, vista compacta, perfiles de HUD y los seis temas con ambas variantes. Cinco clics en ZENTOP abren los créditos.
- En Processes, COLUMNS permite activar PID, VRAM y GPU RAM. APPS agrupa por ruta del ejecutable y puede combinar varias instancias. La CPU se expresa por núcleo o como porcentaje del sistema. CORE solo muestra un número cuando el proceso tiene afinidad con un único procesador lógico. PRIORITY muestra la prioridad base.
- End Process solicita el cierre de las ventanas. Kill Process fuerza la terminación con confirmación y puede causar pérdida de datos. Stop y Continue suspenden y reanudan el proceso. Windows puede restringir las acciones, la afinidad o los detalles. La afinidad cubre un grupo de hasta 64 procesadores lógicos. Estimate PSS aproxima el reparto de páginas compartidas, con hasta siete usuarios por página.
- Resources muestra memoria física y archivos de paginación, tráfico de red, CPU por núcleo y colas de Windows. La disponibilidad de temperatura, potencia, uso de GPU y memoria gráfica depende del equipo y los controladores. Se consultan AMD ADL, ACPI, batería, NVIDIA NVML y, si está en ejecución y expone sus sensores por WMI, LibreHardwareMonitor. Una zona térmica de firmware puede medir otra parte del equipo además de la CPU. En equipos con varias GPU el HUD muestra el máximo de actividad y suma la VRAM observada.
- En File Systems, seleccioná una unidad y usá ANALYZE SELECTED DISK. El mapa usa tamaños lógicos de los archivos accesibles. Omite puntos de unión y otros puntos de reanálisis. Puede contar enlaces duros más de una vez. El mapa muestra solo archivos accesibles. Si hay elementos protegidos se indica cuántos se omitieron y el análisis parcial se mantiene fuera de la caché.
- En HUD, elegí un perfil y pulsá Save & show HUD. Mantené ZENTOP abierto mientras jugás en ventana o sin bordes. El atajo predeterminado es Shift derecho + F12. Para cerrarlo usá Stop HUD. Se muestra en la pantalla principal. La resolución corresponde al área de la ventana activa. FPS, tiempos de cuadro y API gráfica requieren que RivaTuner Statistics Server (RTSS) ya esté midiendo ese juego. Los mínimos se estiman con los percentiles 1 y 0,1 de hasta 1.000 muestras del HUD. Los datos ausentes se indican con un guion.
- Con el MSI y el ZIP, las preferencias quedan en el directorio de configuración del usuario, en ZENTOP. Los análisis van en la caché local del usuario. Esta versión no instala servicios ni controladores.

## Sensores en Windows

Cuando el controlador AMD incluye ADL y admite PMLog, la aplicación lee los sensores disponibles desde el mismo hilo de muestreo que usa el HUD. La potencia del chip (ASIC) y la de la placa (Board) pueden solaparse. No las sumes. El controlador puede exponer solo parte de los sensores, especialmente en gráficas integradas. LibreHardwareMonitor con WMI es una fuente adicional opcional. La detección de proveedores se repite cada 30 segundos mientras se consultan sensores.

La frecuencia de cada procesador lógico se estima con el contador de rendimiento relativo de Windows y la frecuencia nominal. Si falta ese contador, se usa el valor informado por Windows, que puede permanecer fijo. Una raya indica que falta una lectura.

## Compilar y empaquetar

El código compartido está en ZENTOP RUST y las implementaciones específicas en src/windows. Se necesita Rust con el destino x86_64-pc-windows-gnu, MinGW-w64, Python 3.11 o posterior, pkg-config y el entorno GTK 3 de MSYS2 UCRT64 con sus dependencias. En Linux también se usa glib-compile-schemas. El prefijo extraído de MSYS2 debe tener los directorios bin, lib y share. Desde ZENTOP RUST y con UCRT apuntando al prefijo absoluto, usá Bash.

```bash
rustup target add x86_64-pc-windows-gnu
export PKG_CONFIG_ALLOW_CROSS_x86_64_pc_windows_gnu=1
export PKG_CONFIG_LIBDIR_x86_64_pc_windows_gnu="$UCRT/lib/pkgconfig:$UCRT/share/pkgconfig"
export PKG_CONFIG_SYSROOT_DIR_x86_64_pc_windows_gnu="$(dirname "$UCRT")"
cargo build --locked --release --target x86_64-pc-windows-gnu
python3 package-windows.py --gtk "$UCRT"
```

El empaquetador admite --exe para otra ruta de compilación. Copia las dependencias del ejecutable y de los cargadores de imágenes, incluye los temas, fuentes y licencias y genera dist/ZENTOP-Windows-x64.zip. Los binarios GTK proceden de https://repo.msys2.org/mingw/ucrt64/ y se distribuyen con sus avisos en licenses. El código de ZENTOP se distribuye bajo la licencia incluida en LICENSE.

Para generar el EXE portátil y el MSI a partir del mismo ZIP, instalá NSIS con soporte amd64-unicode y wixl en Linux. Desde `ZENTOP RUST` ejecutá el siguiente comando con el ZIP recién generado.

```bash
python3 packaging/distribute.py ../dist/ZENTOP-Windows-x64.zip
```

Los paquetes y sus sumas SHA-256 quedan junto al ZIP. Usá un ZIP de confianza compilado desde la misma versión del proyecto.
