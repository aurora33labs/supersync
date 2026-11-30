<div align="center">

# SuperSync

**El espacio compartido y autoalojado donde tu equipo —y sus agentes de IA— publican archivos, notas y resultados, con versiones.**

[![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/new/template?template=https://github.com/aurora33labs/supersync)
[![Apóyanos en Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/S6S41L37D7)

[Desplegar](#desplegar) · [Conectar Claude Code](#agentes-de-ia-mcp) · [Configuración](docs/configuration.md) · [English](README.md)

</div>

---

SuperSync es una «drop zone» privada y versionada que despliegas tú. Las personas suben archivos y escriben notas desde una web cuidada; agentes como Claude Code o Codex publican en los mismos proyectos mediante un servidor [MCP](https://modelcontextprotocol.io) integrado. Todo se queda en tu servidor.

## Funciones

- **Proyectos con miembros.** El propietario invita a editores y lectores con enlaces de un solo uso; los tokens de agente valen para un proyecto o para todos, de lectura o de publicación.
- **Versiones inmutables.** Cada edición es una versión nueva. Las ediciones en conflicto nunca se pisan; cualquier versión se puede restaurar o comparar.
- **Vista previa de casi todo.** Imágenes, PDF, Word, hojas de cálculo, Markdown (con fórmulas y Mermaid), código, audio, video y modelos 3D, sin descargar.
- **Subidas grandes y reanudables,** por bloques, con verificación SHA-256 y deduplicación. Arrastrar, soltar o pegar.
- **Trabajo en equipo.** Búsqueda de texto completo en todos los proyectos, comentarios con @menciones, notificaciones (en la app y por email), enlaces públicos de solo lectura con caducidad y contraseña, descargas ZIP, mover entre proyectos y etiquetar en lote.
- **Hecho para IA.** El endpoint MCP remoto (`/mcp`) da a los agentes 19 herramientas: buscar, leer, publicar notas, comentar, mover el trabajo por un flujo, subir y descargar archivos de cualquier tamaño sin que los bytes pasen por el chat, y actualizar con control de versión. La actividad muestra qué agente hizo cada cosa.
- **Se conecta con lo que ya usas.** Webhooks firmados por proyecto, métricas Prometheus, logs JSON e inicio de sesión único con cualquier proveedor OpenID Connect.
- **Fácil de mantener.** Un contenedor, un archivo SQLite y una carpeta de archivos. Respaldos opcionales con restic a almacenamiento compatible con S3. Interfaz en inglés y español.
- **Seguro por defecto.** Contraseñas con Argon2id, verificación en dos pasos opcional (TOTP), cookies de sesión HttpOnly con protección CSRF, límites de intentos, CSP estricta, secretos de un solo uso guardados solo como hash, registro de auditoría y límites de almacenamiento por proyecto.

## Desplegar

### Railway (un clic)

1. Pulsa **Deploy on Railway**. Railway construye la imagen y pide un volumen: déjalo montado en `/data`.
2. Define `SUPERSYNC_PUBLIC_URL` con el dominio público que te da Railway (por ejemplo `https://${{RAILWAY_PUBLIC_DOMAIN}}`).
3. Abre los logs del despliegue, copia el **código de configuración** y entra en `/setup` de tu dominio para crear al administrador.

Detalles, tamaños y respaldos: [docs/deploy/railway.md](docs/deploy/railway.md).

### Docker Compose (cualquier servidor)

```bash
git clone https://github.com/aurora33labs/supersync && cd supersync
cp deploy/.env.example deploy/.env      # define SUPERSYNC_PUBLIC_URL y SUPERSYNC_DOMAIN
docker compose -f deploy/compose.yml --env-file deploy/.env --profile caddy up -d
docker compose -f deploy/compose.yml logs supersync | grep "setup code"
```

El perfil `caddy` obtiene los certificados HTTPS automáticamente. Ver [docs/deploy/docker.md](docs/deploy/docker.md).

## Agentes de IA (MCP)

**App de escritorio de Claude y Cowork:** Ajustes → Conectores → Añadir conector personalizado → `https://files.example.com/mcp`, inicia sesión y permite el acceso. **Claude Code, Codex y scripts** usan un token:

1. En SuperSync abre **Ajustes → Agentes de IA**, elige *Todos mis proyectos* (o uno) y crea un token.
2. Pega en una terminal el comando que aparece:

   ```bash
   claude mcp add --transport http --scope user supersync https://files.example.com/mcp \
     --header "Authorization: Bearer ss_pat_…"
   ```

3. Pídele a Claude: *«Sube portada.png al proyecto Web con la etiqueta diseño».*

Los archivos nunca pasan por el chat: el agente recibe un comando `curl` de un solo uso por cada subida o descarga. La misma pantalla da la configuración para Codex y para cualquier cliente MCP. Más en [docs/mcp.md](docs/mcp.md).

También hay una CLI (`supersync --help`) y un servidor MCP local por stdio para uso sin red.

## Desarrollo

Requisitos: Rust 1.96 y Node 24.

```bash
cargo run -p supersync-server -- serve            # API en http://127.0.0.1:8787; muestra un código de configuración
cd apps/web && npm install && npm run dev         # web en http://127.0.0.1:5173 (proxy de /api)
cargo test && (cd apps/web && npm test && npm run build)
```

Lee [CONTRIBUTING.md](CONTRIBUTING.md) antes de abrir un pull request y [SECURITY.md](SECURITY.md) para reportar una vulnerabilidad en privado.

## Licencia

SuperSync es **código abierto** bajo la [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-or-later). Copyright © Aurora33.

- ✅ Úsalo gratis, a título personal o dentro de tu empresa, también para trabajo comercial.
- ✅ Modifícalo y despliégalo para tu equipo o para proyectos de tus clientes.
- ⚖️ Si distribuyes SuperSync o una versión modificada, **o permites usarla a través de la red** (por ejemplo, como servicio alojado), debes ofrecer a esas personas el código fuente completo de tu versión bajo la misma licencia. Nadie puede convertirlo en un producto cerrado.

¿Necesitas otras condiciones (por ejemplo, integrarlo en un producto propietario)? Escríbenos para una licencia comercial.

## Apoyo y servicios

SuperSync es gratis. Si te ahorra tiempo, puedes [invitarnos un café en Ko-fi](https://ko-fi.com/S6S41L37D7).

¿Prefieres no desplegarlo tú? Ofrecemos **instalación y mantenimiento de pago, por trabajo puntual** (despliegue en tu infraestructura, actualizaciones, respaldos, dominios propios), sin suscripciones y sin SaaS. Contáctanos por [Ko-fi](https://ko-fi.com/S6S41L37D7).
