import { useEffect } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Navigate, Route, Routes, useLocation, useNavigate } from 'react-router';
import { api, ApiError } from './api';
import { ART_PX, generate, sprite, toDataUrl } from './forge';
import { LoginPage } from './pages/Login';
import { OwnerPage } from './pages/Owner';
import { TeamsPage } from './pages/Teams';
import { DashboardPage } from './pages/Dashboard';
import { NewRepoPage } from './pages/NewRepo';
import { RepoSettingsPage } from './pages/RepoSettings';
import { SearchPage } from './pages/Search';
import { SettingsPage } from './pages/Settings';
import { CommitPage } from './pages/Commit';
import { CommitsPage } from './pages/Commits';
import { ComparePage } from './pages/Compare';
import { MergeRequestPage } from './pages/MergeRequest';
import { MergeRequestsPage } from './pages/MergeRequests';
import { NewMergeRequestPage } from './pages/NewMergeRequest';
import { ProjectSettingsPage } from './pages/ProjectSettings';
import { NewQuestPage } from './pages/NewQuest';
import { QuestPage } from './pages/Quest';
import { QuestsPage } from './pages/Quests';
import { RepoPage } from './pages/Repo';
import { RepoCodePage } from './pages/RepoCode';
import { TokensPage } from './pages/Tokens';
import { AdminShopPage } from './pages/AdminShop';
import { LeaderboardPage } from './pages/Leaderboard';
import { ProfilePage } from './pages/Profile';
import { PursePage } from './pages/Purse';
import { ShopPage } from './pages/Shop';
import { HeaderStats } from './ui/HeaderStats';
import { Logo } from './ui/Logo';
import { AdminUsersPage } from './pages/AdminUsers';
import { GuildsPage } from './pages/Guilds';
import { SearchBox } from './ui/SearchBox';
import { Sidebar } from './ui/Sidebar';
import { UserMenu } from './ui/UserMenu';
import { Textured } from './ui/Textured';

/** Global chrome: pixel sword cursor and brass/rope scrollbars. */
function useGlobalChrome() {
  useEffect(() => {
    const root = document.documentElement;
    const cur = sprite('sword', true);
    const big = document.createElement('canvas');
    big.width = cur.w * 2;
    big.height = cur.h * 2;
    const small = toDataUrl(cur);
    const ctx = big.getContext('2d');
    if (ctx && small) {
      const img = new Image();
      img.onload = () => {
        ctx.imageSmoothingEnabled = false;
        ctx.drawImage(img, 0, 0, big.width, big.height);
        root.style.setProperty('--cursor', `url(${big.toDataURL()}) 2 2`);
      };
      img.src = small;
    }
    const thumb = toDataUrl(generate('brass', 5, 40, 9));
    const track = toDataUrl(generate('wood', 5, 40, 10, { dir: 'v', plank: 5, dark: true }));
    if (thumb) root.style.setProperty('--scroll-thumb', `url(${thumb})`);
    if (track) root.style.setProperty('--scroll-track', `url(${track})`);
    root.style.setProperty('--art-px', `${ART_PX}px`);
  }, []);
}

/** Old `/p/<slug>/…` links (before owners shared the first URL segment). */
export function legacyPath(pathname: string): string {
  const m = pathname.match(/^\/p\/([^/]+)(?:\/(.*))?$/);
  if (!m) return '/';
  const [, slug, rest = ''] = m;
  const r = rest.match(/^r\/([^/]+)(\/.*)?$/);
  if (r) return `/${slug}/${r[1]}${r[2] ?? ''}`;
  if (rest.startsWith('quests') || rest.startsWith('settings')) return `/${slug}/-/${rest}`;
  return `/${slug}${rest ? `/${rest}` : ''}`;
}

function LegacyRedirect() {
  const loc = useLocation();
  return <Navigate to={`${legacyPath(loc.pathname)}${loc.search}${loc.hash}`} replace />;
}

/** Everything after the header, for signed-in pages. */
export function ShellRoutes() {
  return (
    <Routes>
      <Route path="/" element={<DashboardPage />} />
      <Route path="/teams" element={<TeamsPage />} />
      <Route path="/search" element={<SearchPage />} />
      <Route path="/new" element={<NewRepoPage />} />
      <Route path="/settings" element={<SettingsPage />} />
      <Route path="/tokens" element={<TokensPage />} />
      <Route path="/purse" element={<PursePage />} />
      <Route path="/shop" element={<ShopPage />} />
      <Route path="/admin/shop" element={<AdminShopPage />} />
      <Route path="/admin" element={<AdminUsersPage />} />
      <Route path="/admin/users" element={<AdminUsersPage />} />
      <Route path="/guilds" element={<GuildsPage />} />
      <Route path="/u/:username" element={<ProfilePage />} />
      <Route path="/p/*" element={<LegacyRedirect />} />
      <Route path="/:slug" element={<OwnerPage />} />
      <Route path="/:slug/-/settings" element={<ProjectSettingsPage />} />
      <Route path="/:slug/-/quests" element={<QuestsPage />} />
      <Route path="/:slug/-/quests/new" element={<NewQuestPage />} />
      <Route path="/:slug/-/quests/:number" element={<QuestPage />} />
      <Route path="/:slug/:name" element={<RepoPage />} />
      <Route path="/:slug/:name/tree" element={<RepoCodePage mode="tree" />} />
      <Route path="/:slug/:name/blob" element={<RepoCodePage mode="blob" />} />
      <Route path="/:slug/:name/commits" element={<CommitsPage />} />
      <Route path="/:slug/:name/commit/:oid" element={<CommitPage />} />
      <Route path="/:slug/:name/compare" element={<ComparePage />} />
      <Route path="/:slug/:name/mrs" element={<MergeRequestsPage />} />
      <Route path="/:slug/:name/mrs/new" element={<NewMergeRequestPage />} />
      <Route path="/:slug/:name/mrs/:number" element={<MergeRequestPage />} />
      <Route path="/:slug/:name/leaderboard" element={<LeaderboardPage />} />
      <Route path="/:slug/:name/settings" element={<RepoSettingsPage />} />
      <Route path="*" element={<p className="on-stone">Lost in the dungeon. <a href="/">Back to the hall</a></p>} />
    </Routes>
  );
}

function Shell() {
  const qc = useQueryClient();
  const nav = useNavigate();
  const me = useQuery({ queryKey: ['me'], queryFn: api.me, retry: false });
  const logout = useMutation({
    mutationFn: api.logout,
    onSettled: () => {
      qc.clear();
      nav('/login');
    },
  });
  if (me.isLoading) return null;
  if (me.error instanceof ApiError && me.error.status === 401) return <Navigate to="/login" replace />;
  return (
    <>
      <a href="#main" className="skip-link">
        Skip to content
      </a>
      <Textured as="header" kind="wood" seedKey="beam" opts={{ plank: 8, nails: true, dark: true, lift: -0.18 }} className="beam">
        <Logo />
        <SearchBox />
        <div className="beam-user">
          {me.data && <HeaderStats username={me.data.username} />}
          {me.data && <UserMenu me={me.data} onLeave={() => logout.mutate()} />}
        </div>
      </Textured>
      <div className="shell">
        <Sidebar isAdmin={!!me.data?.is_admin} />
        <main className="main" id="main">
          <ShellRoutes />
        </main>
      </div>
    </>
  );
}

export function App() {
  useGlobalChrome();
  return (
    <Textured kind="stone" seedKey="hall" className="hall">
      <div className="torchlight" aria-hidden />
      <Routes>
        <Route path="/login" element={<LoginPage />} />
        <Route path="/*" element={<Shell />} />
      </Routes>
    </Textured>
  );
}
