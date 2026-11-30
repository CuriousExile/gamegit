import { useEffect } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Navigate, Route, Routes, useNavigate } from 'react-router';
import { api, ApiError } from './api';
import { ART_PX, generate, sprite, toDataUrl } from './forge';
import { LoginPage } from './pages/Login';
import { ProjectPage } from './pages/Project';
import { ProjectsPage } from './pages/Projects';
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
import { MainNav } from './ui/MainNav';
import { AdminUsersPage } from './pages/AdminUsers';
import { GuildsPage } from './pages/Guilds';
import { Button } from './ui/Button';
import { Sprite } from './ui/Sprite';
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
      <Textured as="header" kind="wood" seedKey="beam" opts={{ plank: 8, nails: true, dark: true, lift: -0.18 }} className="beam">
        <div className="logo">
          <Sprite name="sword" scale={3} /> Gamegit
        </div>
        <MainNav isAdmin={!!me.data?.is_admin} />
        <div className="beam-user">
          <span className="on-wood">{me.data?.display_name}</span>
          {me.data && <HeaderStats username={me.data.username} />}
          <Button variant="wood" onClick={() => logout.mutate()} seedKey="logout">
            Leave
          </Button>
        </div>
      </Textured>
      <main className="main">
        <Routes>
          <Route path="/" element={<ProjectsPage />} />
          <Route path="/p/:slug" element={<ProjectPage />} />
          <Route path="/p/:slug/r/:name" element={<RepoPage />} />
          <Route path="/p/:slug/r/:name/tree" element={<RepoCodePage mode="tree" />} />
          <Route path="/p/:slug/r/:name/blob" element={<RepoCodePage mode="blob" />} />
          <Route path="/p/:slug/r/:name/commits" element={<CommitsPage />} />
          <Route path="/p/:slug/r/:name/commit/:oid" element={<CommitPage />} />
          <Route path="/p/:slug/r/:name/compare" element={<ComparePage />} />
          <Route path="/p/:slug/r/:name/mrs" element={<MergeRequestsPage />} />
          <Route path="/p/:slug/r/:name/mrs/new" element={<NewMergeRequestPage />} />
          <Route path="/p/:slug/r/:name/mrs/:number" element={<MergeRequestPage />} />
          <Route path="/p/:slug/settings" element={<ProjectSettingsPage />} />
          <Route path="/p/:slug/quests" element={<QuestsPage />} />
          <Route path="/p/:slug/quests/new" element={<NewQuestPage />} />
          <Route path="/p/:slug/quests/:number" element={<QuestPage />} />
          <Route path="/tokens" element={<TokensPage />} />
          <Route path="/purse" element={<PursePage />} />
          <Route path="/shop" element={<ShopPage />} />
          <Route path="/admin/shop" element={<AdminShopPage />} />
          <Route path="/admin" element={<AdminUsersPage />} />
          <Route path="/admin/users" element={<AdminUsersPage />} />
          <Route path="/guilds" element={<GuildsPage />} />
          <Route path="/u/:username" element={<ProfilePage />} />
          <Route path="/p/:slug/r/:name/leaderboard" element={<LeaderboardPage />} />
          <Route path="*" element={<p className="on-stone">Lost in the dungeon. <a href="/">Back to the hall</a></p>} />
        </Routes>
      </main>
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
