import { useCallback, useContext, useEffect, useMemo, useRef, useState, createContext, type FormEvent, type ReactNode } from "react";
import {
  Activity, ArrowLeft, ArrowUpRight, Check, CheckCircle2, CircleAlert, CloudUpload,
  Code2, Copy, Cpu, ExternalLink, FileArchive, FolderKanban, Github, HardDrive,
  Layers3, LayoutDashboard, LockKeyhole, LogOut, Menu, Moon, Network, Plus,
  RefreshCw, Rocket, Server, Settings, ShieldCheck, Sun, Upload, X
} from "lucide-react";
import {
  BrowserRouter, Link, Navigate, NavLink, Outlet, Route, Routes,
  useLocation, useNavigate, useParams
} from "react-router-dom";
import { QueryClient, QueryClientProvider, useInfiniteQuery, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ApiError, createApi, errorMessage, isNotFound, isUnauthorized,
  sitePublicUrl, type DeploymentHistory, type Project
} from "./lib/api";
import { formatBytes, isValidSiteName, shortId, zipValidationMessage } from "./lib/validation";

type Theme = "light" | "dark";
type SessionContextValue = {
  token: string;
  setToken: (value: string) => void;
  api: ReturnType<typeof createApi>;
};
type ThemeContextValue = {
  theme: Theme;
  toggleTheme: () => void;
};

const SessionContext = createContext<SessionContextValue | null>(null);
const ThemeContext = createContext<ThemeContextValue | null>(null);
const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: false,
      refetchOnWindowFocus: false,
      staleTime: 10_000
    }
  }
});

function useSession(): SessionContextValue {
  const value = useContext(SessionContext);
  if (!value) throw new Error("SessionProvider is missing.");
  return value;
}

function useTheme(): ThemeContextValue {
  const value = useContext(ThemeContext);
  if (!value) throw new Error("ThemeProvider is missing.");
  return value;
}

function SessionProvider({ children }: { children: ReactNode }) {
  const [token, setToken] = useState("");
  const value = useMemo(() => ({
    token,
    setToken,
    api: createApi(token)
  }), [token]);

  return <SessionContext.Provider value={value}>{children}</SessionContext.Provider>;
}

function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState<Theme>(() => {
    try {
      const stored = localStorage.getItem("local-paas.theme");
      if (stored === "light" || stored === "dark") return stored;
    } catch {
      // Theme preference is optional when browser storage is unavailable.
    }
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  });

  const toggleTheme = useCallback(() => {
    setTheme((current) => current === "light" ? "dark" : "light");
  }, []);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      localStorage.setItem("local-paas.theme", theme);
    } catch {
      // The selected theme still applies for this page session.
    }
  }, [theme]);

  return <ThemeContext.Provider value={{ theme, toggleTheme }}>{children}</ThemeContext.Provider>;
}

function App() {
  return (
    <QueryClientProvider client={queryClient}>
      <SessionProvider>
        <ThemeProvider>
          <BrowserRouter>
            <Routes>
              <Route path="/login" element={<LoginPage />} />
              <Route element={<RequireSession />}>
                <Route element={<AppShell />}>
                  <Route index element={<DashboardPage />} />
                  <Route path="/projects" element={<ProjectsPage />} />
                  <Route path="/projects/:site" element={<ProjectPage />} />
                  <Route path="/projects/:site/deployments" element={<ProjectPage />} />
                  <Route path="/projects/:site/settings" element={<FuturePage kind="project-settings" />} />
                  <Route path="/integrations" element={<FuturePage kind="integrations" />} />
                  <Route path="/infrastructure" element={<FuturePage kind="infrastructure" />} />
                  <Route path="/settings" element={<SettingsPage />} />
                </Route>
              </Route>
              <Route path="*" element={<NotFoundPage />} />
            </Routes>
          </BrowserRouter>
        </ThemeProvider>
      </SessionProvider>
    </QueryClientProvider>
  );
}

function RequireSession() {
  const { token } = useSession();
  return token ? <Outlet /> : <Navigate to="/login" replace />;
}

function LoginPage() {
  const { setToken } = useSession();
  const { theme, toggleTheme } = useTheme();
  const navigate = useNavigate();
  const [tokenInput, setTokenInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [showToken, setShowToken] = useState(false);

  async function connect(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setError("");

    const candidateToken = tokenInput.trim();

    if (!/^[a-zA-Z0-9]{32,128}$/.test(candidateToken)) {
      setError("El token debe tener entre 32 y 128 caracteres ASCII alfanuméricos.");
      return;
    }

    setBusy(true);
    try {
      const candidateApi = createApi(candidateToken);
      const health = await candidateApi.health();
      if (health.status !== "ok") throw new Error("La API respondió con un estado inesperado.");

      await candidateApi.listProjects(null, 1);
      queryClient.clear();
      setToken(candidateToken);
      navigate("/", { replace: true });
    } catch (requestError) {
      if (isUnauthorized(requestError)) {
        setError("La API está operativa, pero el token no fue aceptado. Comprueba el valor e inténtalo de nuevo.");
      } else {
        setError(errorMessage(requestError));
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="login-layout">
      <div className="login-topbar">
        <Brand />
        <button className="icon-button" type="button" onClick={toggleTheme} aria-label={theme === "dark" ? "Activar tema claro" : "Activar tema oscuro"}>
          {theme === "dark" ? <Sun size={18} /> : <Moon size={18} />}
        </button>
      </div>
      <div className="login-main">
        <div className="login-aside">
          <div className="eyebrow"><span className="eyebrow-dot" /> SELF-HOSTED · LOCAL FIRST</div>
          <h1>Tu infraestructura.<br /><span>Tu control.</span></h1>
          <p>Publica y administra tus aplicaciones desde una consola local, sin perder de vista qué está activo y cómo recuperarlo.</p>
          <div className="login-feature-list">
            <div><ShieldCheck size={17} /><span>Acceso administrativo local</span></div>
            <div><Rocket size={17} /><span>Publicación por versiones</span></div>
            <div><RefreshCw size={17} /><span>Rollback explícito y verificable</span></div>
          </div>
          <div className="login-aside-foot"><span className="pulse-dot" /> API en loopback · No expuesta a Internet</div>
        </div>
        <section className="login-card">
          <div className="login-card-heading">
            <div className="icon-tile"><LockKeyhole size={20} /></div>
            <div>
              <h2>Conectar con tu servidor</h2>
              <p>Introduce el token administrativo local.</p>
            </div>
          </div>
          <form onSubmit={connect} className="form-stack">
            <label className="field-label" htmlFor="admin-token">Token administrativo</label>
            <div className="input-with-action">
              <input
                id="admin-token"
                type={showToken ? "text" : "password"}
                value={tokenInput}
                onChange={(event) => setTokenInput(event.target.value)}
                placeholder="Pega tu token local"
                autoComplete="off"
                spellCheck={false}
                required
              />
              <button className="input-action" type="button" onClick={() => setShowToken((value) => !value)}>
                {showToken ? "Ocultar" : "Mostrar"}
              </button>
            </div>
            <div className="field-hint">El token permanece únicamente en la memoria de esta pestaña. No se guarda en el navegador.</div>

            <div className="field-hint">La autorización se verifica consultando el catálogo real, incluso si no hay proyectos.</div>

            {error && <InlineAlert tone="error">{error}</InlineAlert>}
            <button className="button button-primary button-block" type="submit" disabled={busy}>
              {busy ? <><span className="spinner" /> Comprobando conexión…</> : <>Conectar al dashboard <ArrowUpRight size={16} /></>}
            </button>
          </form>
          <div className="login-card-foot">
            <span><span className="status-dot status-dot-neutral" /> Destino local</span>
            <code>/api → 127.0.0.1:8080</code>
          </div>
        </section>
      </div>
      <footer className="login-footer"><span>Local PaaS <span className="muted">· prototipo v0.1</span></span><span>Diseñado para un único operador</span></footer>
    </div>
  );
}

function Brand() {
  return (
    <div className="brand">
      <div className="brand-mark"><Layers3 size={19} strokeWidth={2.2} /></div>
      <span>local<span className="brand-light">paas</span><sup>LAB</sup></span>
    </div>
  );
}

const navItems = [
  { to: "/", label: "Resumen", icon: LayoutDashboard, end: true },
  { to: "/projects", label: "Proyectos", icon: FolderKanban, end: false },
  { to: "/integrations", label: "Integraciones", icon: Network, end: false, future: true },
  { to: "/infrastructure", label: "Infraestructura", icon: Server, end: false, future: true }
];

function AppShell() {
  const { api, setToken } = useSession();
  const { theme, toggleTheme } = useTheme();
  const navigate = useNavigate();
  const location = useLocation();
  const queryClient = useQueryClient();
  const [drawerOpen, setDrawerOpen] = useState(false);
  const health = useQuery({
    queryKey: ["health"],
    queryFn: api.health,
    refetchInterval: 30_000,
    retry: false
  });

  const pageLabel = location.pathname.startsWith("/projects/")
    ? location.pathname.endsWith("/deployments") ? "Despliegues" : location.pathname.endsWith("/settings") ? "Configuración del proyecto" : "Proyecto"
    : navItems.find((item) => item.to === location.pathname)?.label || "Configuración";

  function signOut() {
    queryClient.clear();
    setToken("");
    navigate("/login", { replace: true });
  }

  return (
    <div className="app-frame">
      {drawerOpen && <button className="drawer-scrim" aria-label="Cerrar navegación" onClick={() => setDrawerOpen(false)} />}
      <aside className={"sidebar" + (drawerOpen ? " sidebar-open" : "")}>
        <div className="sidebar-brand"><Brand /><button className="icon-button sidebar-close" onClick={() => setDrawerOpen(false)} aria-label="Cerrar menú"><X size={18} /></button></div>
        <div className="workspace-switcher">
          <div className="workspace-avatar">L</div>
          <div className="workspace-copy"><strong>Local workspace</strong><span>Instancia local</span></div>
          <span className="workspace-chevron">⌄</span>
        </div>
        <div className="nav-caption">WORKSPACE</div>
        <nav className="main-nav" aria-label="Navegación principal">
          {navItems.map((item) => {
            const Icon = item.icon;
            return (
              <NavLink key={item.to} to={item.to} end={item.end} onClick={() => setDrawerOpen(false)} className={({ isActive }) => "nav-link" + (isActive ? " nav-link-active" : "")}>
                <Icon size={17} strokeWidth={1.9} /><span>{item.label}</span>
                {item.future && <span className="nav-soon">DEMO</span>}
              </NavLink>
            );
          })}
        </nav>
        <div className="sidebar-spacer" />
        <div className="sidebar-server-card">
          <div className="server-card-top"><span className="status-dot status-dot-neutral" /><span>Servidor local</span><span className="server-card-live">LOCAL</span></div>
          <div className="server-address">127.0.0.1:8080</div>
          <div className="server-card-foot"><ShieldCheck size={13} /> Solo loopback</div>
        </div>
        <div className="sidebar-bottom">
          <NavLink to="/settings" className={({ isActive }) => "nav-link" + (isActive ? " nav-link-active" : "")} onClick={() => setDrawerOpen(false)}>
            <Settings size={17} /><span>Configuración</span>
          </NavLink>
          <div className="sidebar-version">Local PaaS <span>v0.1 experimental</span></div>
        </div>
      </aside>

      <div className="app-content">
        <header className="topbar">
          <div className="topbar-left">
            <button className="icon-button mobile-menu" onClick={() => setDrawerOpen(true)} aria-label="Abrir navegación"><Menu size={19} /></button>
            <div className="breadcrumbs"><span>Workspace</span><span className="breadcrumb-separator">/</span><strong>{pageLabel}</strong></div>
          </div>
          <div className="topbar-actions">
            <div className={"api-indicator" + (health.isSuccess ? " api-online" : health.isError ? " api-offline" : "")}>
              <span className="status-dot" />
              <span>{health.isLoading ? "Comprobando API" : health.isSuccess ? "API operativa" : "API sin conexión"}</span>
            </div>
            <button className="icon-button" onClick={toggleTheme} aria-label={theme === "dark" ? "Activar tema claro" : "Activar tema oscuro"}>
              {theme === "dark" ? <Sun size={17} /> : <Moon size={17} />}
            </button>
            <div className="topbar-divider" />
            <button className="operator-button" onClick={signOut} title="Cerrar sesión">
              <div className="operator-avatar">OP</div><span>Operador</span><LogOut size={15} />
            </button>
          </div>
        </header>
        <main className="main-content"><Outlet /></main>
      </div>
    </div>
  );
}

function useProjects() {
  const { api } = useSession();
  return useInfiniteQuery({
    queryKey: ["projects"],
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) => api.listProjects(pageParam),
    getNextPageParam: (page) => page.pagination.next_cursor ?? undefined,
    retry: false
  });
}

function CatalogError({ error, retry }: { error: unknown; retry: () => void }) {
  return <InlineAlert tone={isUnauthorized(error) ? "error" : "warning"}>
    <div className="alert-content"><strong>No se pudo consultar el catálogo</strong><span>{errorMessage(error)}</span><button className="text-button" onClick={retry}><RefreshCw size={14} /> Reintentar consulta</button></div>
  </InlineAlert>;
}

function DashboardPage() {
  const { api } = useSession();
  const catalog = useProjects();
  const projects = catalog.data?.pages.flatMap((page) => page.items) ?? [];
  const navigate = useNavigate();
  const health = useQuery({ queryKey: ["health"], queryFn: api.health, retry: false });
  const [siteInput, setSiteInput] = useState("");
  const [siteError, setSiteError] = useState("");

  function openSite(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const site = siteInput.trim();
    if (!isValidSiteName(site)) {
      setSiteError("Usa minúsculas, números y guiones; de 1 a 63 caracteres.");
      return;
    }
    navigate("/projects/" + encodeURIComponent(site));
  }

  return (
    <div className="page-stack">
      <PageHeader eyebrow="OVERVIEW" title="Resumen" description="Estado de tu plataforma y acceso rápido a los sitios que administras." />
      <section className="welcome-panel">
        <div className="welcome-copy">
          <div className="eyebrow"><span className="eyebrow-dot" /> TU ENTORNO LOCAL</div>
          <h2>Todo lo que publicas,<br /><span>bajo tu control.</span></h2>
          <p>Administra versiones estáticas, comprueba qué está activo y recupera una publicación anterior cuando lo necesites.</p>
          <div className="welcome-actions">
            <Link className="button button-light" to="/projects"><FolderKanban size={16} /> Ver proyectos</Link>
            <Link className="button button-ghost-light" to="/projects"><Plus size={16} /> Abrir o desplegar sitio</Link>
          </div>
        </div>
        <div className="welcome-visual" aria-hidden="true">
          <div className="orb orb-one" /><div className="orb orb-two" />
          <div className="terminal-card">
            <div className="terminal-head"><span /><span /><span /><b>local-paas / status</b></div>
            <div className="terminal-line"><i>$</i> paas status</div>
            <div className="terminal-output"><span className="terminal-ok">●</span> api <b>{health.isSuccess ? "operational" : health.isLoading ? "checking" : "unavailable"}</b></div>
            <div className="terminal-output"><span className="terminal-muted">○</span> deployments <b>on demand</b></div>
            <div className="terminal-line terminal-cursor"><i>$</i> <span /></div>
          </div>
          <div className="floating-check"><Check size={17} /></div>
        </div>
      </section>

      <section className="stat-grid">
        <div className="stat-card">
          <div className="stat-card-top"><span className="stat-icon stat-icon-green"><Activity size={18} /></span><span className="stat-label">API local</span></div>
          <div className="stat-value stat-value-status">{health.isLoading ? "Comprobando" : health.isSuccess ? "Operativa" : "Sin conexión"}</div>
          <div className="stat-foot">{health.isSuccess ? "GET /health · respuesta correcta" : "GET /health · consulta el servidor"}</div>
        </div>
        <div className="stat-card">
          <div className="stat-card-top"><span className="stat-icon stat-icon-blue"><FolderKanban size={18} /></span><span className="stat-label">Proyectos consultados</span></div>
          <div className="stat-value">{catalog.isError || catalog.isPending ? "—" : projects.length + (catalog.hasNextPage ? "+" : "")}</div>
          <div className="stat-foot">Catálogo del servidor · páginas consultadas</div>
        </div>
        <div className="stat-card">
          <div className="stat-card-top"><span className="stat-icon stat-icon-violet"><Server size={18} /></span><span className="stat-label">Recursos del host</span><span className="demo-tag">FUTURO</span></div>
          <div className="stat-value stat-value-muted">No disponible</div>
          <div className="stat-foot">CPU, RAM y disco requieren una API futura</div>
        </div>
      </section>

      <section className="content-grid dashboard-grid">
        <div className="panel">
          <div className="panel-heading">
            <div><h3>Proyectos del servidor</h3><p>Datos consultados en el catálogo SQLite.</p></div>
            <Link to="/projects" className="text-link">Ver todos <ArrowUpRight size={14} /></Link>
          </div>
          {catalog.isPending ? <LoadingPanel label="Consultando catálogo…" /> :
            catalog.isError ? <CatalogError error={catalog.error} retry={() => void catalog.refetch()} /> :
            projects.length === 0 ? (
              <EmptyState icon={<FolderKanban size={22} />} title="Todavía no hay proyectos" description="Publica el primer ZIP para empezar." action={<Link to="/projects" className="button button-secondary button-small"><Plus size={15} /> Abrir sitio</Link>} />
            ) : (
              <div className="site-list">
                {projects.slice(0, 5).map((project) => <SiteListItem key={project.slug} project={project} onOpen={() => navigate("/projects/" + encodeURIComponent(project.slug))} />)}
              </div>
            )}
        </div>

        <div className="panel quick-open-panel">
          <div className="panel-heading"><div><h3>Abrir un sitio</h3><p>Escribe su nombre para consultar el historial.</p></div><span className="quick-icon"><Rocket size={17} /></span></div>
          <form onSubmit={openSite} className="form-stack compact-form">
            <label className="field-label" htmlFor="quick-site">Nombre del sitio</label>
            <input id="quick-site" value={siteInput} onChange={(event) => { setSiteInput(event.target.value); setSiteError(""); }} placeholder="mi-aplicacion" autoComplete="off" spellCheck={false} />
            {siteError && <span className="field-error">{siteError}</span>}
            <button type="submit" className="button button-primary button-block"><ArrowUpRight size={16} /> Abrir proyecto</button>
          </form>
          <div className="info-note"><CircleAlert size={15} /><span>También puedes abrir un nombre nuevo para publicar su primer ZIP.</span></div>
        </div>
      </section>
      <div className="footer-note"><ShieldCheck size={14} /> Los estados se consultan a la API real. Las métricas no disponibles no se estiman.</div>
    </div>
  );
}

function ProjectsPage() {
  const catalog = useProjects();
  const projects = catalog.data?.pages.flatMap((page) => page.items) ?? [];
  const navigate = useNavigate();
  const [siteInput, setSiteInput] = useState("");
  const [error, setError] = useState("");
  const [search, setSearch] = useState("");

  function openSite(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const site = siteInput.trim();
    if (!isValidSiteName(site)) {
      setError("Nombre no válido. Usa de 1 a 63 caracteres: a-z, 0-9 y guiones internos.");
      return;
    }
    navigate("/projects/" + encodeURIComponent(site));
  }

  const term = search.trim().toLowerCase();
  const filteredProjects = projects.filter((project) => [project.slug, project.display_name, project.description].some((value) => value?.toLowerCase().includes(term)));

  return (
    <div className="page-stack">
      <PageHeader eyebrow="WORKSPACE" title="Proyectos" description="Abre un sitio existente o crea su primera publicación mediante un ZIP." action={<span className="soft-badge"><span className="status-dot status-dot-success" /> Modo local</span>} />
      <div className="project-toolbar panel">
        <form className="open-site-form" onSubmit={openSite}>
          <div className="field-grow">
            <label className="field-label" htmlFor="project-name">Nombre del sitio</label>
            <input id="project-name" value={siteInput} onChange={(event) => { setSiteInput(event.target.value); setError(""); }} placeholder="mi-aplicacion" autoComplete="off" spellCheck={false} />
            {error && <span className="field-error">{error}</span>}
          </div>
          <button className="button button-primary" type="submit"><ArrowUpRight size={16} /> Abrir por nombre</button>
        </form>
      </div>
      <div className="section-heading-row">
        <div><h3>Catálogo global</h3><p>El filtro se aplica a las páginas cargadas.</p></div>
        <div className="search-box"><input value={search} onChange={(event) => setSearch(event.target.value)} placeholder="Filtrar sitios…" aria-label="Filtrar sitios" /><span>/</span></div>
      </div>
      {catalog.isPending ? <LoadingPanel label="Consultando catálogo…" /> :
        catalog.isError && !catalog.isFetchNextPageError ? <CatalogError error={catalog.error} retry={() => void catalog.refetch()} /> :
        filteredProjects.length === 0 ? (
          <EmptyState icon={<FolderKanban size={23} />} title={projects.length ? "No hay coincidencias en las páginas cargadas" : "No hay proyectos"} description={projects.length ? "Cambia el filtro o carga más proyectos." : "Abre un nombre para publicar el primer ZIP."} />
        ) : (
          <div className="project-card-grid">
            {filteredProjects.map((project) => <ProjectCard key={project.slug} project={project} onOpen={() => navigate("/projects/" + encodeURIComponent(project.slug))} />)}
          </div>
        )}
      {catalog.isFetchNextPageError && <CatalogError error={catalog.error} retry={() => void catalog.fetchNextPage()} />}
      <div className="section-heading-row">
        <span>{projects.length} proyectos consultados</span>
        <button className="button button-secondary button-small" disabled={catalog.isFetching} onClick={() => void catalog.refetch()}><RefreshCw size={15} /> Actualizar</button>
        {catalog.hasNextPage && <button className="button button-primary button-small" disabled={catalog.isFetching} onClick={() => void catalog.fetchNextPage()}>{catalog.isFetchingNextPage ? "Cargando…" : "Cargar más"}</button>}
      </div>
    </div>
  );
}

function ProjectCard({ project, onOpen }: { project: Project; onOpen: () => void }) {
  return (
    <article className="project-card">
      <div className="project-card-top"><div className="project-avatar"><Code2 size={18} /></div></div>
      <h3>{project.display_name || project.slug}</h3>
      <p className="project-card-url">{project.slug}</p>
      {project.description && <p>{project.description}</p>}
      <div className="project-card-status"><span className={"status-dot " + (project.status === "active" ? "status-dot-success" : "status-dot-neutral")} />{project.status === "active" ? "Publicación activa" : "Sin publicación activa"}</div>
      <p>{project.release_count} versiones · {formatBytes(project.used_bytes)}</p>
      <button className="button button-secondary button-block" onClick={onOpen}>Abrir proyecto <ArrowUpRight size={15} /></button>
    </article>
  );
}

function SiteListItem({ project, onOpen }: { project: Project; onOpen: () => void }) {
  return (
    <button className="site-list-item" onClick={onOpen}>
      <div className="site-list-icon"><Code2 size={16} /></div>
      <div className="site-list-copy"><strong>{project.display_name || project.slug}</strong><span>{project.current_release ? "Versión " + shortId(project.current_release, 6) : "Sin publicación activa"}</span></div>
      <span className="site-list-state"><span className={"status-dot " + (project.status === "active" ? "status-dot-success" : "status-dot-neutral")} /><ArrowUpRight size={15} /></span>
    </button>
  );
}

function ProjectPage() {
  const { site = "" } = useParams();
  const { api } = useSession();
  const location = useLocation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [deployOpen, setDeployOpen] = useState(false);
  const [rollbackTarget, setRollbackTarget] = useState<string | null>(null);
  const [rollbackBusy, setRollbackBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [rollbackError, setRollbackError] = useState("");
  const [selectedRelease, setSelectedRelease] = useState<string | null>(null);
  const isDeployments = location.pathname.endsWith("/deployments");
  const catalogProject = useQuery({
    queryKey: ["project", site],
    queryFn: () => api.getProject(site),
    enabled: isValidSiteName(site),
    retry: false
  });
  const project = catalogProject.isSuccess ? catalogProject.data.project : undefined;
  const history = useQuery({
    queryKey: ["history", site],
    queryFn: () => api.history(site),
    enabled: isValidSiteName(site),
    retry: false
  });

  async function refreshHistory() {
    // Do not refetch all loaded pages during a deployment; reset the catalog to page one.
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["history", site] }),
      queryClient.invalidateQueries({ queryKey: ["project", site] }),
      queryClient.resetQueries({ queryKey: ["projects"] })
    ]);
  }

  async function performRollback() {
    if (!rollbackTarget || !history.data || rollbackTarget === history.data.current) return;
    setRollbackBusy(true);
    setRollbackError("");
    try {
      await api.rollback(site, rollbackTarget);
      await refreshHistory();
      setNotice("La publicación activa se actualizó al identificador seleccionado.");
      setRollbackTarget(null);
      setSelectedRelease(null);
    } catch (error) {
      setRollbackError(errorMessage(error));
      await refreshHistory();
    } finally {
      setRollbackBusy(false);
    }
  }

  const publicUrl = isValidSiteName(site) ? sitePublicUrl(site) : "";

  return (
    <div className="page-stack">
      <PageHeader
        eyebrow="PROYECTO"
        title={project?.display_name || site || "Sitio"}
        description="Publicación estática · Catálogo de proyectos"
        back={<Link to="/projects" className="back-link"><ArrowLeft size={15} /> Proyectos</Link>}
        action={<button className="button button-primary" onClick={() => { setNotice(""); setDeployOpen(true); }} disabled={!isValidSiteName(site)}><Upload size={16} /> Desplegar ZIP</button>}
      />
      {!isValidSiteName(site) ? (
        <InlineAlert tone="error">El nombre del sitio no cumple el contrato del servidor.</InlineAlert>
      ) : (
        <>
          <div className="project-summary-bar">
            <div className="project-summary-site"><div className="project-avatar large"><Code2 size={19} /></div><div><strong>{site}</strong>{project?.status === "active" && <a href={publicUrl} target="_blank" rel="noreferrer">{publicUrl} <ExternalLink size={12} /></a>}</div></div>
            <div className="project-summary-status">
              {catalogProject.isPending ? <span className="soft-badge"><span className="spinner small-spinner" /> Consultando</span> :
                project?.status === "active" ? <span className="status-badge status-active"><span className="status-dot status-dot-success" /> Publicación activa</span> :
                (project?.status === "offline" || isNotFound(catalogProject.error)) ? <span className="status-badge status-neutral"><span className="status-dot status-dot-neutral" /> Sin publicación</span> :
                isUnauthorized(catalogProject.error) ? <span className="status-badge status-danger"><span className="status-dot status-dot-danger" /> No autorizado</span> :
                <span className="status-badge status-warning"><span className="status-dot status-dot-warning" /> Estado desconocido</span>}
            </div>
          </div>

          <div className="project-tabs" role="tablist" aria-label="Secciones del proyecto">
            <Link role="tab" aria-selected={!isDeployments} className={!isDeployments ? "project-tab active" : "project-tab"} to={"/projects/" + encodeURIComponent(site)}>Resumen</Link>
            <Link role="tab" aria-selected={isDeployments} className={isDeployments ? "project-tab active" : "project-tab"} to={"/projects/" + encodeURIComponent(site) + "/deployments"}>Despliegues</Link>
            <Link role="tab" aria-selected={false} className="project-tab future-tab" to={"/projects/" + encodeURIComponent(site) + "/settings"}>Configuración <span>FUTURO</span></Link>
          </div>

          {notice && <InlineAlert tone="success" onClose={() => setNotice("")}>{notice}</InlineAlert>}
          {catalogProject.isError && !isNotFound(catalogProject.error) && <CatalogError error={catalogProject.error} retry={() => void catalogProject.refetch()} />}
          {project && !isDeployments && <ProjectMetadata key={project.slug} project={project} onSaved={async () => {
            await queryClient.invalidateQueries({ queryKey: ["project", site] });
            await queryClient.resetQueries({ queryKey: ["projects"] });
          }} />}

          {history.isLoading && <LoadingPanel label="Consultando el historial del sitio…" />}
          {history.isError && isNotFound(history.error) && (
            <EmptyState icon={<CloudUpload size={24} />} title={project?.status === "offline" ? "El proyecto está sin publicación activa" : "Este sitio todavía no tiene una publicación"} description="Publica un ZIP con index.html en la raíz. El servidor verificará los límites del archivo." action={<button className="button button-primary" onClick={() => setDeployOpen(true)}><Upload size={16} /> Publicar primer ZIP</button>} />
          )}
          {history.isError && !isNotFound(history.error) && (
            <InlineAlert tone={isUnauthorized(history.error) ? "error" : "warning"}>
              <div className="alert-content"><strong>{isUnauthorized(history.error) ? "Autorización rechazada" : "No se pudo consultar el historial"}</strong><span>{errorMessage(history.error)}</span><button className="text-button" onClick={() => history.refetch()}><RefreshCw size={14} /> Reintentar consulta</button></div>
            </InlineAlert>
          )}

          {history.isSuccess && !isDeployments && (
            <ProjectOverview site={site} history={history.data} publicUrl={publicUrl} onDeploy={() => setDeployOpen(true)} onViewDeployments={() => navigate("/projects/" + encodeURIComponent(site) + "/deployments")} />
          )}

          {history.isSuccess && isDeployments && (
            <DeploymentsPanel
              history={history.data}
              selectedRelease={selectedRelease}
              onSelectRelease={setSelectedRelease}
              onRollback={setRollbackTarget}
            />
          )}

          {rollbackError && <InlineAlert tone="error" onClose={() => setRollbackError("")}>{rollbackError}</InlineAlert>}
        </>
      )}

      {deployOpen && isValidSiteName(site) && (
        <DeployDialog
          site={site}
          onClose={() => setDeployOpen(false)}
          onRefresh={refreshHistory}
          onPublished={async () => {
            setNotice("La nueva versión se publicó correctamente.");
          }}
        />
      )}
      {rollbackTarget && history.data && (
        <ConfirmDialog
          title="Restaurar versión"
          description="Esta operación cambiará la publicación activa del sitio. La versión actual dejará de recibir tráfico, pero seguirá en el historial."
          current={history.data.current}
          target={rollbackTarget}
          busy={rollbackBusy}
          onCancel={() => setRollbackTarget(null)}
          onConfirm={performRollback}
        />
      )}
    </div>
  );
}

function ProjectMetadata({ project, onSaved }: { project: Project; onSaved: () => Promise<void> }) {
  const { api } = useSession();
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  function startEditing() {
    setName(project.display_name ?? "");
    setDescription(project.description ?? "");
    setError("");
    setSaved(false);
    setEditing(true);
  }
  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await api.updateProject(project.slug, { display_name: name, description });
      setEditing(false);
      setSaved(true);
      await onSaved();
    } catch (err) {
      setError(errorMessage(err) + " Consulta el proyecto antes de volver a guardar.");
    } finally {
      setBusy(false);
    }
  }
  return <section className="panel">
    <div className="panel-heading"><div><h3>Datos del proyecto</h3><p>{project.slug} · {project.release_count} versiones · {formatBytes(project.used_bytes)}</p></div>
      {!editing && <button className="button button-secondary button-small" onClick={startEditing}>Editar metadatos</button>}
    </div>
    {saved && <InlineAlert tone="success" onClose={() => setSaved(false)}>Metadatos guardados.</InlineAlert>}
    {editing ? <form className="form-stack" onSubmit={save}>
      <label className="field-label" htmlFor="display-name">Nombre visible</label>
      <input id="display-name" value={name} maxLength={80} onChange={(event) => setName(event.target.value)} disabled={busy} />
      <label className="field-label" htmlFor="project-description">Descripción</label>
      <textarea id="project-description" value={description} maxLength={500} onChange={(event) => setDescription(event.target.value)} disabled={busy} rows={3} />
      <p className="field-hint">Deja un campo vacío para limpiarlo. El slug no cambia.</p>
      {error && <InlineAlert tone="error">{error}</InlineAlert>}
      <div className="table-actions"><button type="button" className="button button-secondary" disabled={busy} onClick={() => setEditing(false)}>Cancelar</button><button type="submit" className="button button-primary" disabled={busy}>{busy ? "Guardando…" : "Guardar"}</button></div>
    </form> : <p>{project.description || "Sin descripción."}</p>}
  </section>;
}

function ProjectOverview({
  site, history, publicUrl, onDeploy, onViewDeployments
}: {
  site: string;
  history: DeploymentHistory;
  publicUrl: string;
  onDeploy: () => void;
  onViewDeployments: () => void;
}) {
  return (
    <div className="page-stack nested-stack">
      <section className="content-grid overview-grid">
        <div className="panel current-release-panel">
          <div className="panel-heading"><div><h3>Versión publicada</h3><p>Estado leído desde el puntero current.</p></div><span className="status-badge status-active"><span className="status-dot status-dot-success" /> ACTIVA</span></div>
          <div className="release-id-block"><span>IDENTIFICADOR DE VERSIÓN</span><strong>{shortId(history.current, 12)}</strong><CopyButton value={history.current} label="Copiar UUID" /></div>
          <div className="release-panel-footer"><span>{history.releases.length} versiones registradas</span><button className="text-link" onClick={onViewDeployments}>Ver historial <ArrowUpRight size={14} /></button></div>
        </div>
        <div className="panel public-url-panel">
          <div className="panel-heading"><div><h3>URL pública local</h3><p>Gateway estático del servidor.</p></div><span className="stat-icon stat-icon-green"><ExternalLink size={17} /></span></div>
          <div className="url-copy-row"><code>{publicUrl}</code><CopyButton value={publicUrl} label="Copiar URL" /></div>
          <a className="button button-secondary button-block" href={publicUrl} target="_blank" rel="noreferrer">Abrir sitio <ArrowUpRight size={15} /></a>
          <div className="field-hint">El enlace solo estará disponible mientras el gateway local esté activo.</div>
        </div>
      </section>
      <section className="panel">
        <div className="panel-heading"><div><h3>Acciones del proyecto</h3><p>Operaciones disponibles en la API v0.1.</p></div></div>
        <div className="action-row">
          <div className="action-row-icon"><Upload size={18} /></div><div className="action-row-copy"><strong>Publicar una nueva versión</strong><span>Sube un ZIP para actualizar {site}. La versión actual permanece activa si falla.</span></div>
          <button className="button button-primary button-small" onClick={onDeploy}>Desplegar ZIP</button>
        </div>
        <div className="action-row">
          <div className="action-row-icon action-row-icon-muted"><RefreshCw size={18} /></div><div className="action-row-copy"><strong>Consultar versiones anteriores</strong><span>Revisa los identificadores disponibles y restaura una versión inactiva.</span></div>
          <button className="button button-secondary button-small" onClick={onViewDeployments}>Ver despliegues</button>
        </div>
      </section>
      <div className="info-note"><CircleAlert size={15} /><span>El backend v0.1 no registra fecha, autor, commit, duración ni métricas por versión. Esta vista muestra únicamente datos confirmados por la API.</span></div>
    </div>
  );
}

function DeploymentsPanel({
  history, selectedRelease, onSelectRelease, onRollback
}: {
  history: DeploymentHistory;
  selectedRelease: string | null;
  onSelectRelease: (value: string | null) => void;
  onRollback: (value: string) => void;
}) {
  const selected = history.releases.find((release) => release === selectedRelease);
  return (
    <div className="page-stack nested-stack">
      <section className="panel">
        <div className="panel-heading">
          <div><h3>Versiones registradas</h3><p>El servidor devuelve UUID ordenados lexicográficamente, no por fecha.</p></div>
          <span className="count-pill">{history.releases.length} versiones</span>
        </div>
        {history.releases.length === 0 ? (
          <EmptyState icon={<FileArchive size={22} />} title="No hay versiones registradas" description="Publica un ZIP para crear la primera versión." />
        ) : (
          <div className="table-wrap">
            <table className="data-table">
              <thead><tr><th>Identificador</th><th>Estado</th><th className="align-right">Acción</th></tr></thead>
              <tbody>
                {history.releases.map((release) => {
                  const active = release === history.current;
                  return (
                    <tr key={release} className={selectedRelease === release ? "selected-row" : ""}>
                      <td><button className="uuid-button" onClick={() => onSelectRelease(selectedRelease === release ? null : release)}><span className="uuid-icon"><Code2 size={14} /></span><code>{shortId(release, 12)}</code></button></td>
                      <td>{active ? <span className="status-badge status-active"><span className="status-dot status-dot-success" /> Activa</span> : <span className="status-badge status-neutral">Inactiva</span>}</td>
                      <td className="align-right">
                        <div className="table-actions">
                          <CopyButton value={release} label="Copiar UUID" compact />
                          <button className="button button-secondary button-xs" disabled={active} onClick={() => onRollback(release)}>Restaurar</button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </section>
      {selected && (
        <section className="panel release-detail-panel">
          <div className="panel-heading"><div><h3>Detalle de versión</h3><p>Identificador completo devuelto por la API.</p></div><button className="icon-button" onClick={() => onSelectRelease(null)} aria-label="Cerrar detalle"><X size={17} /></button></div>
          <div className="detail-uuid"><code>{selected}</code><CopyButton value={selected} label="Copiar UUID" /></div>
          <div className="detail-meta"><span>Estado</span><strong>{selected === history.current ? "Versión activa" : "Versión inactiva"}</strong></div>
          {selected !== history.current && <button className="button button-primary" onClick={() => onRollback(selected)}><RefreshCw size={15} /> Restaurar esta versión</button>}
        </section>
      )}
    </div>
  );
}

function DeployDialog({
  site, onClose, onPublished, onRefresh
}: {
  site: string;
  onClose: () => void;
  onPublished: () => Promise<void>;
  onRefresh: () => Promise<void>;
}) {
  const { api } = useSession();
  const [file, setFile] = useState<File | null>(null);
  const [stage, setStage] = useState<"select" | "confirm" | "success">("select");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [uncertain, setUncertain] = useState(false);
  const [result, setResult] = useState<{ release: string; url: string } | null>(null);
  const validation = zipValidationMessage(file);
  const publicUrl = sitePublicUrl(site);

  async function publish() {
    if (!file || validation) {
      setError(validation || "Selecciona un ZIP.");
      return;
    }
    setBusy(true);
    setError("");
    setUncertain(false);
    try {
      const response = await api.deploy(site, file);
      setResult({ release: response.release, url: response.url });
      setStage("success");
      await onPublished();
      try {
        await onRefresh();
      } catch {
        // The API confirmed publication; a failed refresh does not undo that response.
      }
    } catch (requestError) {
      setError(errorMessage(requestError));
      try {
        await onRefresh();
      } catch {
        // The error state remains visible; no automatic POST retry is attempted.
      }
      if (!(requestError instanceof ApiError) || requestError.status === 0) setUncertain(true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal onClose={onClose} labelledBy="deploy-dialog-title">
      <div className="modal-heading">
        <div className="modal-icon"><CloudUpload size={20} /></div>
        <div><h2 id="deploy-dialog-title">{stage === "success" ? "Versión publicada" : "Desplegar ZIP"}</h2><p>{site} · hosting estático</p></div>
        <button className="icon-button modal-close" onClick={onClose} aria-label="Cerrar"><X size={18} /></button>
      </div>
      {stage === "select" && (
        <div className="modal-body">
          <label className="dropzone" htmlFor="zip-upload">
            <div className="dropzone-icon"><Upload size={21} /></div>
            <strong>{file ? file.name : "Selecciona tu archivo ZIP"}</strong>
            <span>{file ? formatBytes(file.size) : "Arrastra aquí o busca un archivo en tu equipo"}</span>
            <span className="dropzone-link">Elegir archivo</span>
            <input id="zip-upload" type="file" accept=".zip,application/zip" onChange={(event) => { setFile(event.target.files?.[0] || null); setError(""); }} />
          </label>
          <div className="requirements-list">
            <div><CheckCircle2 size={15} /><span>ZIP con <code>index.html</code> en la raíz</span></div>
            <div><CheckCircle2 size={15} /><span>Máximo 32 MiB comprimidos</span></div>
            <div><ShieldCheck size={15} /><span>Servidor valida 128 MiB expandidos y 5.000 entradas</span></div>
          </div>
          {validation && file && <InlineAlert tone="error">{validation}</InlineAlert>}
          {error && <InlineAlert tone="error">{error}</InlineAlert>}
          <div className="modal-footer">
            <button className="button button-secondary" onClick={onClose}>Cancelar</button>
            <button className="button button-primary" disabled={!file || Boolean(validation)} onClick={() => { setError(""); setStage("confirm"); }}>Continuar <ArrowUpRight size={15} /></button>
          </div>
        </div>
      )}
      {stage === "confirm" && (
        <div className="modal-body">
          <div className="confirm-summary">
            <div className="confirm-summary-row"><span>Sitio</span><strong>{site}</strong></div>
            <div className="confirm-summary-row"><span>Archivo</span><strong>{file?.name}</strong></div>
            <div className="confirm-summary-row"><span>Tamaño</span><strong>{file ? formatBytes(file.size) : "—"}</strong></div>
            <div className="confirm-summary-row"><span>URL prevista</span><code>{publicUrl}</code></div>
          </div>
          <InlineAlert tone="warning">Al publicar, el servidor recibirá el ZIP como cuerpo binario. La versión activa solo cambiará si el despliegue termina correctamente.</InlineAlert>
          {error && <InlineAlert tone="error">{error}</InlineAlert>}
          <div className="modal-footer">
            <button className="button button-secondary" onClick={() => setStage("select")} disabled={busy}>Volver</button>
            <button className="button button-primary" onClick={publish} disabled={busy}>{busy ? <><span className="spinner" /> Publicando…</> : <><Rocket size={15} /> Publicar versión</>}</button>
          </div>
        </div>
      )}
      {stage === "success" && result && (
        <div className="modal-body">
          <div className="success-mark"><Check size={26} /></div>
          <div className="success-copy"><h3>El servidor confirmó la publicación.</h3><p>La respuesta incluye un nuevo identificador de versión y una URL.</p></div>
          <div className="confirm-summary">
            <div className="confirm-summary-row"><span>Versión</span><div className="confirm-value"><code>{result.release}</code><CopyButton value={result.release} label="Copiar UUID" /></div></div>
            <div className="confirm-summary-row"><span>URL</span><code>{result.url}</code></div>
          </div>
          <div className="modal-footer">
            <button className="button button-secondary" onClick={onClose}>Cerrar</button>
            <a className="button button-primary" href={result.url} target="_blank" rel="noreferrer">Abrir sitio <ArrowUpRight size={15} /></a>
          </div>
        </div>
      )}
      {error && stage !== "select" && stage !== "confirm" && <InlineAlert tone="error">{error}</InlineAlert>}
      {uncertain && (
        <div className="uncertain-note"><CircleAlert size={16} /><span>La respuesta no pudo confirmarse. Se solicitó actualizar el historial; verifica la versión activa antes de volver a publicar. No se repetirá el POST automáticamente.</span></div>
      )}
    </Modal>
  );
}

function ConfirmDialog({
  title, description, current, target, busy, onCancel, onConfirm
}: {
  title: string;
  description: string;
  current: string;
  target: string;
  busy: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return (
    <Modal onClose={onCancel} labelledBy="rollback-dialog-title">
      <div className="modal-heading">
        <div className="modal-icon modal-icon-warning"><RefreshCw size={20} /></div>
        <div><h2 id="rollback-dialog-title">{title}</h2><p>Confirma el cambio de publicación.</p></div>
        <button className="icon-button modal-close" onClick={onCancel} aria-label="Cerrar"><X size={18} /></button>
      </div>
      <div className="modal-body">
        <p className="modal-description">{description}</p>
        <div className="rollback-comparison">
          <div><span>ACTUAL</span><code>{shortId(current, 10)}</code></div>
          <div className="rollback-arrow"><ArrowLeft size={17} /></div>
          <div><span>OBJETIVO</span><code>{shortId(target, 10)}</code></div>
        </div>
        <div className="modal-footer">
          <button className="button button-secondary" onClick={onCancel} disabled={busy}>Cancelar</button>
          <button className="button button-danger" onClick={onConfirm} disabled={busy}>{busy ? <><span className="spinner" /> Restaurando…</> : <><RefreshCw size={15} /> Confirmar rollback</>}</button>
        </div>
      </div>
    </Modal>
  );
}

function Modal({ children, onClose, labelledBy }: { children: ReactNode; onClose: () => void; labelledBy: string }) {
  const dialogRef = useRef<HTMLElement>(null);

  useEffect(() => {
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const dialog = dialogRef.current;
    dialog?.focus();

    function handleKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
        return;
      }
      if (event.key !== "Tab" || !dialog) return;
      const focusable = Array.from(dialog.querySelectorAll<HTMLElement>(
        'button:not([disabled]), a[href], input:not([disabled]), [tabindex]:not([tabindex="-1"])'
      )).filter((element) => element.offsetParent !== null);
      if (focusable.length === 0) {
        event.preventDefault();
        dialog.focus();
        return;
      }
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    }

    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
      previous?.focus();
    };
  }, [onClose]);

  return (
    <div className="modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <section ref={dialogRef} className="modal-card" role="dialog" aria-modal="true" aria-labelledby={labelledBy} tabIndex={-1}>
        {children}
      </section>
    </div>
  );
}

function CopyButton({ value, label, compact = false }: { value: string; label: string; compact?: boolean }) {
  const [copied, setCopied] = useState(false);
  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      setCopied(false);
    }
  }
  return (
    <button className={"copy-button" + (compact ? " copy-button-compact" : "")} onClick={copy} type="button" title={label} aria-label={label}>
      {copied ? <Check size={14} /> : <Copy size={14} />}<span>{copied ? "Copiado" : compact ? "" : label}</span>
    </button>
  );
}

function FuturePage({ kind }: { kind: "integrations" | "infrastructure" | "project-settings" }) {
  const content = {
    integrations: {
      eyebrow: "PLATAFORMA · FUTURO",
      title: "Integraciones",
      description: "Conecta repositorios y automatiza despliegues cuando exista el contrato de integración.",
      cards: [
        { title: "GitHub", detail: "GitHub App, repositorios permitidos y webhooks firmados.", icon: Github, status: "No implementado" },
        { title: "Webhooks", detail: "Eventos de despliegue y validación de firmas HMAC.", icon: Network, status: "No implementado" }
      ]
    },
    infrastructure: {
      eyebrow: "PLATAFORMA · FUTURO",
      title: "Infraestructura",
      description: "Una vista unificada de nodos, servicios y recursos del host.",
      cards: [
        { title: "CPU del host", detail: "Métrica ilustrativa; no existe endpoint de telemetría.", icon: Cpu, status: "42% · Demo" },
        { title: "Memoria", detail: "Métrica ilustrativa; no existe endpoint de telemetría.", icon: Activity, status: "68% · Demo" },
        { title: "Almacenamiento", detail: "Métrica ilustrativa; no existe endpoint de telemetría.", icon: HardDrive, status: "31% · Demo" }
      ]
    },
    "project-settings": {
      eyebrow: "PROYECTO · FUTURO",
      title: "Configuración del proyecto",
      description: "Dominios, TLS, variables y secretos se habilitarán cuando exista una API segura para gestionarlos.",
      cards: [
        { title: "Dominios y TLS", detail: "DNS esperado, verificación y estado del certificado.", icon: Network, status: "No implementado" },
        { title: "Variables y secretos", detail: "Valores enmascarados, rotación y alcance por entorno.", icon: LockKeyhole, status: "No implementado" }
      ]
    }
  }[kind];

  return (
    <div className="page-stack">
      <PageHeader eyebrow={content.eyebrow} title={content.title} description={content.description} />
      <div className="preview-banner"><span className="demo-tag large-demo">DEMO</span><div><strong>Vista anticipada del producto</strong><p>Esta pantalla muestra la dirección de diseño. No realiza operaciones ni consulta métricas del servidor.</p></div></div>
      <div className="future-card-grid">
        {content.cards.map((card) => {
          const Icon = card.icon;
          return (
            <article className="future-card" key={card.title}>
              <div className="future-card-top"><div className="stat-icon stat-icon-blue"><Icon size={19} /></div><span className="demo-tag">DEMO</span></div>
              <h3>{card.title}</h3><p>{card.detail}</p>
              <div className="future-card-foot"><span className="status-dot status-dot-neutral" />{card.status}</div>
            </article>
          );
        })}
      </div>
      <div className="info-note"><CircleAlert size={15} /><span>Estas funciones no forman parte de la API v0.1. No se muestran controles que aparenten ejecutar acciones reales.</span></div>
    </div>
  );
}

function SettingsPage() {
  const { theme, toggleTheme } = useTheme();
  const { setToken } = useSession();
  const navigate = useNavigate();
  const queryClient = useQueryClient();

  function endSession() {
    queryClient.clear();
    setToken("");
    navigate("/login", { replace: true });
  }

  return (
    <div className="page-stack">
      <PageHeader eyebrow="PREFERENCIAS" title="Configuración" description="Preferencias locales de esta consola." />
      <section className="panel settings-panel">
        <div className="settings-row">
          <div className="settings-icon"><Sun size={18} /></div>
          <div className="settings-copy"><strong>Apariencia</strong><span>Elige el tema de la consola. La preferencia se guarda en este navegador.</span></div>
          <button className="button button-secondary button-small" onClick={toggleTheme}>{theme === "dark" ? <Sun size={15} /> : <Moon size={15} />}{theme === "dark" ? "Tema claro" : "Tema oscuro"}</button>
        </div>
        <div className="settings-row">
          <div className="settings-icon"><LockKeyhole size={18} /></div>
          <div className="settings-copy"><strong>Sesión administrativa</strong><span>El token se mantiene en memoria y se descarta al cerrar sesión o recargar la pestaña.</span></div>
          <button className="button button-danger-outline button-small" onClick={endSession}><LogOut size={15} /> Cerrar sesión</button>
        </div>
        <div className="settings-row">
          <div className="settings-icon"><ShieldCheck size={18} /></div>
          <div className="settings-copy"><strong>Entorno de ejecución</strong><span>La consola se comunica con la API mediante un proxy local de desarrollo.</span></div>
          <span className="soft-badge">127.0.0.1:8080</span>
        </div>
      </section>
      <div className="info-note"><CircleAlert size={15} /><span>Usuarios, roles, auditoría y configuración del servidor aún no están disponibles.</span></div>
    </div>
  );
}

function PageHeader({
  eyebrow, title, description, action, back
}: {
  eyebrow: string;
  title: string;
  description: string;
  action?: ReactNode;
  back?: ReactNode;
}) {
  return (
    <div className="page-header">
      <div className="page-header-copy">
        {back && <div className="page-header-back">{back}</div>}
        <div className="eyebrow">{eyebrow}</div>
        <h1>{title}</h1>
        <p>{description}</p>
      </div>
      {action && <div className="page-header-action">{action}</div>}
    </div>
  );
}

function EmptyState({ icon, title, description, action }: { icon: ReactNode; title: string; description: string; action?: ReactNode }) {
  return (
    <div className="empty-state">
      <div className="empty-state-icon">{icon}</div>
      <h3>{title}</h3><p>{description}</p>
      {action && <div className="empty-state-action">{action}</div>}
    </div>
  );
}

function LoadingPanel({ label }: { label: string }) {
  return <div className="loading-panel"><span className="spinner" /><span>{label}</span></div>;
}

function InlineAlert({ children, tone, onClose }: { children: ReactNode; tone: "error" | "warning" | "success"; onClose?: () => void }) {
  const Icon = tone === "success" ? CheckCircle2 : CircleAlert;
  return (
    <div className={"inline-alert alert-" + tone} role={tone === "error" ? "alert" : "status"}>
      <Icon size={17} /><div className="inline-alert-content">{children}</div>
      {onClose && <button className="icon-button" onClick={onClose} aria-label="Cerrar aviso"><X size={15} /></button>}
    </div>
  );
}

function NotFoundPage() {
  return (
    <div className="not-found">
      <div className="brand-mark"><Layers3 size={20} /></div>
      <span className="eyebrow">404 · RUTA NO ENCONTRADA</span>
      <h1>No encontramos esta página.</h1>
      <p>La ruta no existe en este prototipo.</p>
      <Link className="button button-primary" to="/">Volver al resumen <ArrowUpRight size={15} /></Link>
    </div>
  );
}

export default App;
