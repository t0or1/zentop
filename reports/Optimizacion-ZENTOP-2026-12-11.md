# ZENTOP Rust · Revisión de rendimiento del 11 de diciembre de 2026

Comparé la revisión b1df2d0 con los cambios locales en el proyecto Rust. Los resultados corresponden a operaciones individuales en este equipo Linux con Intel i915. El porcentaje de cada fila se refiere a la duración de esa operación. La prueba de particiones, por ejemplo, excluye la consulta al sistema de archivos. No se pueden sumar los porcentajes ni convertirlos directamente en ahorro de CPU de toda la aplicación.

## Qué medí

Usé compilaciones release, cuatro pares de calentamiento y 20 pares medidos por caso. Alterné el orden de ejecución de ambas versiones. La última columna indica en cuántos pares la versión nueva tardó menos. Se incluyen todas las observaciones de la tabla en el [CSV](Optimizacion-ZENTOP-2026-12-11.csv).

| Trabajo medido | Antes, ms | Después, ms | Variación | Pares más rápidos |
|---|---:|---:|---:|---:|
| Lista de procesos · 120 actualizaciones | 39,904 | 19,535 | -51,0 % | 20/20 |
| Árbol con orden estable · 120 actualizaciones | 35,892 | 24,192 | -32,6 % | 20/20 |
| Árbol con cambios de orden · 120 actualizaciones | 59,355 | 48,017 | -19,1 % | 19/20 |
| Muestreo de la tabla · 30 lecturas | 37,710 | 36,096 | -4,3 % | 17/20 |
| Muestreo para el gráfico circular · 30 lecturas | 35,750 | 20,872 | -41,6 % | 20/20 |
| Gráfico circular · 2.000 actualizaciones | 38,436 | 8,374 | -78,2 % | 20/20 |
| 32 particiones sin cambios · 300 actualizaciones | 32,141 | 1,502 | -95,3 % | 20/20 |
| Cargar y liberar 16.000 entradas · 6 veces | 30,135 | 26,386 | -12,4 % | 18/20 |
| Guardar 18.000 entradas · tiempo de pared | 7,411 | 1,201 | -83,8 % | 20/20 |
| Guardar 18.000 entradas · tiempo de CPU | 7,384 | 1,186 | -83,9 % | 20/20 |
| Guardar 18.000 entradas en tmpfs | 7,351 | 1,195 | -83,7 % | 20/20 |
| 420 procesos simulados con límite 1.024 · 30 lecturas | 18,049 | 18,037 | -0,1 % | 11/20 |
| Guardado en la serie con esperas altas · tiempo de pared | 50,076 | 51,189 | +2,2 % | 8/20 |

Las pruebas de lista y árbol usaron 800 procesos con cinco cambios por actualización. Medí el tiempo de CPU del hilo durante la aplicación de los datos, sin la espera del compositor. La prueba de gráfico circular también usó CPU del hilo y 800 procesos con datos estables. Para los demás casos medí tiempo transcurrido salvo donde se indica CPU. Las pruebas de muestreo consultaron /proc en vivo, con alrededor de 260 procesos y sin activar la lectura opcional de GPU. La carga real fluctúa entre corridas.

## Diagnóstico, cambios y límites

- **Procesos.** El modelo GTK mantenía las filas, pero el código recorría sus iteradores y reconstruía el orden en cada ciclo. Ahora usa los [iteradores persistentes de GTK](https://docs.gtk.org/gtk3/flags.TreeModelFlags.html) que verificó la prueba del modelo. La lista parte del orden anterior. El árbol comprueba los pares de hermanos adyacentes y vuelve a ordenar los grupos afectados. Cuando cambia la identidad o el vínculo de un nodo se reconstruye el árbol. El primer intento solo aceleraba árboles estables. Con cambios de orden pasó de 61,11 a 60,62 ms, lo que motivó la segunda estrategia.
- **Muestreo.** Para ver un cambio arbitrario de CPU o memoria todavía hay que consultar cada proceso visible. La identificación conserva PID y hora de inicio. Los datos de usuario se releen desde el descriptor de status cuando corresponde. El gráfico evita status e io y la tabla recupera ambos al volver. En 36 barridos con strace las aperturas de status en la tabla pasaron de 3380 a 260. En el gráfico las aperturas de status e io pasaron de 3382 y 261 a 0 y 0. Medí aperturas de archivos, no la cantidad total de lecturas. El [manual de procfs](https://docs.kernel.org/filesystems/proc.html) explica las restricciones de identidad y la información por proceso.
- **Límite de archivos.** Dividir el presupuesto en tres partes iguales perjudicó la prueba con 420 procesos y un límite de 1.024 descriptores. Pasó de 17,75 a 21,10 ms. La implementación conserva primero los cupos de stat e io, reserva 64 descriptores y usa el sobrante para status. Con presupuesto suficiente puede mantener un descriptor adicional por PID, hasta 4.096 adicionales. En el escenario restringido el resultado está cerca de la referencia y no demuestra una aceleración consistente.
- **Gráfico circular.** El ordenamiento completo se reemplazó por siete líderes con inserción después de los empates, usando [partition_point de Rust](https://doc.rust-lang.org/std/primitive.slice.html#method.partition_point). Se inspeccionan todos los procesos porque cualquiera podría entrar entre los siete. En torno al umbral 0,05 se vuelve a sumar en orden descendente. Una prueba reprodujo la aparición de una octava porción por redondeo. Los gráficos históricos calculan los extremos en el primer dibujo tras recibir una muestra y reutilizan las etiquetas si el valor permanece igual.
- **Discos.** La comparación de valores visibles evita lecturas de GTK y reformateos. La ordenación de carpetas se hace en el hilo de escaneo. La carga reutiliza los nombres y el guardado escribe tuplas prestadas mediante [la interfaz de serialización de Serde](https://serde.rs/impl-serialize.html), con reemplazo atómico del archivo. Se declaró serde_core como dependencia directa, ya presente en Cargo.lock. El búfer de 64 KiB ganó 17 de 20 pares en disco frente al de 8 KiB. La configuración conserva 8 KiB. El pico mediano de RSS del programa de prueba de carga y guardado fue de 11068 KiB antes y 7764 KiB después, en cinco ejecuciones por versión.
- **Variabilidad del almacenamiento.** Una serie intermedia, antes de ampliar el búfer, registró guardados de más de 100 ms en ambas versiones. La última fila conserva esa medición intermedia. Las filas de guardado anteriores corresponden al búfer definitivo. Repetí la prueba midiendo tiempo de CPU y tiempo de pared y usé tmpfs como control. Guardar sigue siendo síncrono en GTK. El coste de serialización bajó y una espera del sistema de archivos aún puede bloquear la ventana. Eliminar esa espera requeriría coordinar la confirmación de guardado, los errores, el cierre y los cambios de montaje.
- **Resto de la revisión.** Se conservaron los intervalos de muestreo, la pausa al minimizar, la actualización de historiales, la comprobación de identidad en DRM y la deduplicación de memoria de GPU. Las pruebas cubren reutilización de PID y clientes compartidos. Se revisaron también recursos, sensores, temas, configuración, acciones, arranque e instalación. No medí GPU dedicada NVIDIA o AMD física, ni otros equipos, ni autonomía de batería.

## Verificación

La referencia pasó 96 pruebas. La revisión final pasó 102, sin fallos ni omisiones, con GTK en XWayland sobre Weston aislado. Se ejecutaron cargo fmt --all --check, cargo clippy --offline --locked --all-targets -- -D warnings, cargo build --offline --locked --release, cargo test --offline --locked --release --no-fail-fast -- --include-ignored y git diff --check.

Comparé 160 actualizaciones de lista y 160 de árbol con cambios de orden, CPU, memoria, cantidad de filas, PID reutilizados y cambios de padre. Ruta GTK, PID, texto de CPU y texto de memoria coincidieron byte por byte. En las pruebas de 800 procesos se verificaron 600 notificaciones de cambio y cero inserciones o borrados durante cada lote. Se comparó el JSON de los escaneos ignorando solo la hora nueva. Estos resultados delimitan los casos ensayados. No prueban un límite absoluto de rendimiento.
