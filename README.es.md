![SuperSync: un espacio para tu equipo y sus agentes de IA](docs/img/cover.es.png)

<p align="center"><a href="README.md">English</a> · <b>Español</b></p>

<p align="center">
  <a href="https://railway.com/new/template?template=https://github.com/aurora33labs/supersync"><img src="https://railway.com/button.svg" alt="Desplegar en Railway" height="36"></a>
  <a href="https://ko-fi.com/aurora33"><img src="https://ko-fi.com/img/githubbutton_sm.svg" alt="Apóyanos en Ko-fi" height="36"></a>
</p>

# SuperSync

Un espacio privado, en tu propio servidor, donde tu equipo y sus agentes de IA comparten archivos, notas y resultados. Cada cambio se guarda como una versión nueva, así que nada se sobrescribe.

![Cómo funciona: personas y agentes publican en tu servidor; después revisan y comparten](docs/img/how-it-works.es.png)

## Instálalo con un prompt

Pega esto en un agente de IA que pueda ejecutar comandos en tu computadora o servidor (Claude Code, Codex, Gemini CLI…):

```text
Instálame SuperSync siguiendo paso a paso https://github.com/aurora33labs/supersync/blob/main/INSTALL.md. Primero pregúntame si solo quiero probarlo en esta computadora o publicarlo en un dominio. Dime qué hace cada comando antes de ejecutarlo y, al terminar, dame la dirección y el código de configuración. Háblame en español.
```

## Instálalo a mano

Necesitas [Docker](https://docs.docker.com/get-docker/). Para probarlo en tu computadora:

```bash
git clone https://github.com/aurora33labs/supersync && cd supersync
echo 'SUPERSYNC_PUBLIC_URL=http://localhost:8787' > deploy/.env
docker compose -f deploy/compose.yml --env-file deploy/.env up -d --build
docker compose -f deploy/compose.yml --env-file deploy/.env logs supersync | grep "setup code"
```

La primera vez compila todo y puede tardar varios minutos. Después abre <http://localhost:8787/setup> y escribe el código para crear al administrador.

Para publicarlo para tu equipo (guías en inglés): [tu propio servidor con HTTPS](docs/deploy/docker.md) o [Railway](docs/deploy/railway.md).

## Qué puedes hacer

- **Compartir por proyecto.** Invita a editores y lectores con enlaces de un solo uso.
- **Ver sin descargar.** Imágenes, PDF, Word, hojas de cálculo, Markdown, código, audio, video y modelos 3D.
- **Trabajar en equipo.** Búsqueda, comentarios con @menciones, notificaciones y un flujo por proyecto.
- **Enviar archivos grandes.** Las subidas se reanudan si se corta la conexión.
- **Publicar un enlace.** De solo lectura, con caducidad y contraseña si quieres.
- **Mantenerlo fácil.** Un contenedor, un archivo SQLite y una carpeta. La interfaz está en español e inglés.

![Versiones: edita, detecta conflictos y restaura](docs/img/versions.es.png)

## Conecta tu IA

Los agentes usan SuperSync mediante su servidor [MCP](https://modelcontextprotocol.io), con 20 herramientas para buscar, leer, publicar, comentar y avanzar el trabajo.

- **App de Claude:** Configuración → Conectores → Agregar conector personalizado → `https://tu-dominio/mcp`. Necesita una dirección HTTPS pública.
- **Claude Code, Codex y otros:** en SuperSync abre **Ajustes → Agentes de IA**, crea un token y pega el comando que te muestra.

Después pide: *«Sube cover.png al proyecto Sitio web con la etiqueta diseño».* Más en [docs/mcp.md](docs/mcp.md) (en inglés).

## Documentación

Las guías están en inglés.

| Quiero… | Leer |
|---|---|
| Instalarlo con un agente | [INSTALL.md](INSTALL.md) |
| Publicarlo en un servidor o en Railway | [Docker](docs/deploy/docker.md) · [Railway](docs/deploy/railway.md) |
| Cambiar ajustes, correo o inicio de sesión único | [Configuración](docs/configuration.md) |
| Respaldarlo, actualizarlo o monitorearlo | [Operación](docs/operations.md) |
| Desarrollar o contribuir | [CONTRIBUTING.md](CONTRIBUTING.md) · [API](docs/openapi.json) |
| Reportar una vulnerabilidad | [SECURITY.md](SECURITY.md) |

## Apoya el proyecto

SuperSync es gratis. Si te sirve, [invítanos un café en Ko-fi](https://ko-fi.com/aurora33). También ofrecemos instalación y mantenimiento con un pago único: escríbenos por ahí.

## Licencia

[AGPL-3.0-or-later](LICENSE) © Aurora33. Puedes usarlo gratis, también en tu trabajo, y modificarlo. Si lo distribuyes **o lo ofreces a otras personas por una red**, debes compartir el código fuente completo de tu versión con la misma licencia. ¿Necesitas otros términos? Escríbenos para una licencia comercial.
