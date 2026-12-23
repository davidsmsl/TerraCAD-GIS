# Modelador 3D externo (prototipo)

TerraCAD-GIS puede pedirle una pieza 3D a un **programa aparte**: le pasa un guion con las
instrucciones de modelado, el programa escribe un archivo STL u OBJ y TerraCAD-GIS lo inserta en
el dibujo como malla de caras (capa `PIEZAS-3D`).

El modelador no se incluye ni se enlaza dentro de TerraCAD-GIS: corre como un proceso propio, así
cada programa conserva su licencia. Hay que instalarlo por separado.

## Cómo activarlo

1. Instala el modelador (por ejemplo Sculta) siguiendo las instrucciones de su proyecto.
2. Copia `sculta.json` a la carpeta de configuración de TerraCAD-GIS con el nombre
   `modelador-externo.json`. Esa carpeta es `%APPDATA%\CADCraft` en Windows,
   `~/Library/Application Support/CADCraft` en macOS y `~/.config/cadcraft` en Linux.
3. Si el programa no está en la ruta del sistema, pon su ruta completa en `program`.
4. En TerraCAD-GIS: menú **Civil-ING ▸ 3D Part from Script...** (comando `civil.model3d`), o
   **Civil-ING ▸ Import 3D Mesh...** (`civil.mesh.import`) para un STL u OBJ que ya tengas.

Mientras no exista `modelador-externo.json`, TerraCAD-GIS no ejecuta ningún programa. Un
complemento (`.tcgplugin`) o un dibujo no pueden elegir qué programa se ejecuta.

## El archivo

| Campo | Qué es |
|---|---|
| `name` | Nombre que se muestra en los mensajes. |
| `program` | El programa: ruta completa o nombre en la ruta del sistema. |
| `args` | Los argumentos, sin intérprete de comandos. `{script}` es el archivo del guion y `{out}` el archivo que el modelador debe escribir. |
| `output` | Formato que escribe el modelador: `stl` u `obj`. |
| `script_extension` | Extensión del archivo del guion. |
| `timeout_s` | Segundos antes de detener el modelador (máximo 600). |

## Estado

Prototipo. Probado el 23 de diciembre de 2026 con Sculta 0.4.7 (paquete `sculta-3d` de npm):
una placa con un agujero y un engranaje llegaron al dibujo como mallas de caras con sus
medidas, y un guion con un error devolvió el mensaje de Sculta.

Con el paquete de npm, `program` es la ruta del ejecutable `sculta` que instala npm (en Windows,
`sculta.cmd`). `--scene` hace que Sculta escriba todas las piezas del guion, no solo la última.

Sculta recibe un guion en su propio lenguaje (`sculta spec` lo describe), no una descripción en
palabras: el paso de "descripción → guion" (con el asistente de IA) queda para una siguiente
versión.
