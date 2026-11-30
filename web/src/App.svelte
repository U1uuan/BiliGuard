<script lang="ts">
  import { onMount } from 'svelte';
  import RuleDebug from './RuleDebug.svelte';
  import EnginePanel from './EnginePanel.svelte';

  type Row = Record<string, string | number | boolean | null>;
  type Settings = { sync_minutes: number; interval_ms: number; workers: number; unfollow_hours: number; automatic: number; rotate_blacklist: number };
  type ScanSpeed = { key: string; label: string; workers: number; interval_ms: number };
  type ReasonOption = { key: string; label: string; count: number };
  type Dashboard = {
    account: { mid: string; name: string; face: string; logged: boolean; expired: boolean };
    follow: { status: string; last: number; count: number; expected: number; complete: boolean; error: string };
    whitelist: number; manual: number; detected: number; candidates: number; blocked: number; black_synced: number; failures: number;
    queued: number; running: number; cpu: number; memory: number; db_size: number; settings: Settings;
    ranking: { enabled: boolean; next: number; message: string };
    scan_speed: ScanSpeed;
    scan_speeds: ScanSpeed[];
  };
  type Video = { aid: string; bvid: string; title: string; mid: string; published: number; expected: number };
  type Result = { mid: string; status: string; detail: string };

  const groups = [
    { label: '工作台', items: [['home','概览','◈'],['videos','视频搜索','⌕'],['scans','扫描任务','≋'],['detections','检测结果','◇']] },
    { label: '名单管理', items: [['candidates','黑名单候选','◎'],['black','已拉黑账号','⊘'],['follow','关注白名单','✓'],['manual','手动白名单','＋'],['protection','保护名单','◷']] },
    { label: '系统', items: [['rules','检测规则','≡'],['debug','规则调试','⊞'],['login','B 站账号','○'],['logs','操作日志','▤'],['settings','系统设置','⚙']] }
  ];
  const descriptions: Record<string,string> = {
    home:'查看登录、关注同步和评论扫描状态。',videos:'输入关键词、BV 号、AV 号或 B 站视频链接。',
    scans:'查看扫描进度和已完成记录，暂停后可从已保存的位置继续。',
    detections:'查看原评论、命中关键词和规则给出的判断理由。',candidates:'已核实拉黑的账号会移出候选，可在「已拉黑账号」查看。',
    black:'查看当前账号的 B 站黑名单及相关本地检测证据。',follow:'完整关注快照。同步异常时保留最近一次有效名单。',
    manual:'添加你希望始终受到保护的账号。',protection:'管理取消关注冷却期和取消拉黑豁免。',
    rules:'查看 Cleaner 的原版离线规则，或用同一规则重新筛选历史评论。',
    debug:'检查单条或批量评论的命中证据，并把人工判断保存为测试样本。',
    login:'使用哔哩哔哩客户端扫码，授权这个本地工作台访问你的账号。',
    logs:'查询本地写入记录、关系操作结果及待核验事项。',settings:'调整扫描频率、关注同步与拉黑模式。'
  };
  const names: Record<string,string> = {
    queued:'排队中',running:'进行中',done:'已完成',paused:'已暂停',failed:'失败',ok:'完整',stale:'待确认',
    pending:'待核验',unknown:'结果未知',verified:'已核验',rejected:'已拒绝',resolved:'已查询',block:'拉黑',unblock:'取消拉黑',unfollow:'取消关注冷却',
    AI_CONFIRMED:'明确 AI 证据',AI_LIKELY:'疑似 AI',HUMAN_ORIGINAL:'旧版无充分证据',UNCERTAIN:'待判定',WEAK_MATCH:'仅弱特征',NO_EVIDENCE:'无有效证据',
    blocked:'已拉黑',unblocked:'未拉黑',self:'自己的账号',follow:'已关注',manual:'手动白名单',protected:'保护中',
    waiting:'等待扫码',scanned:'已扫码，请在手机上确认',expired:'二维码已失效',logged:'登录成功'
  };
  let view = $state('home');
  let debugID = $state('');
  let dash = $state<Dashboard>();
  let rows = $state<Row[]>([]);
  let scans = $state<Row[]>([]);
  let showCompletedScans = $state(false);
  let videos = $state<Video[]>([]);
  let selected = $state<string[]>([]);
  let filter = $state('');
  let reasonOptions = $state<ReasonOption[]>([]);
  let selectedReasons = $state<string[]>([]);
  let detectionVerdict = $state('');
  let legacyDetections = $state(false);
  let retainedOnly = $state(false);
  let detectionBlock = $state('');
  let search = $state('');
  let notice = $state('');
  let error = $state('');
  let busy = $state(false);
  let page = $state(0);
  let logKind = $state('logs');
  let manualMID = $state('');
  let note = $state('');
  let qr = $state('');
  let qrState = $state('');
  let polling = false;
  let pollTimer: ReturnType<typeof setTimeout>;
  let settings = $state<Settings>({sync_minutes:5,interval_ms:800,workers:2,unfollow_hours:24,automatic:0,rotate_blacklist:0});
  let riskAccepted = $state(false);
  let protect = $state(true);
  let results = $state<Result[]>([]);
  let routeVersion = 0;

  const heading = $derived(groups.flatMap(group => group.items).find(item => item[0] === view)?.[1] ?? '概览');
  const selectedSet = $derived(new Set(selected));
  const selectableList = $derived(view === 'black' || view === 'candidates' || view === 'protection');
  const shownScans = $derived(showCompletedScans ? rows : scans);
  const pageIDs = $derived(view === 'videos' ? videos.map(video => video.aid)
    : rows.filter(row => canSelectAccount(row)).map(row => String(row.mid)));
  const allPageSelected = $derived(pageIDs.length > 0 && pageIDs.every(id => selectedSet.has(id)));
  const somePageSelected = $derived(pageIDs.some(id => selectedSet.has(id)));
  const statusLabel = (s: unknown) => names[String(s)] ?? String(s ?? '—');
  const date = (n: unknown) => Number(n) ? new Date(Number(n) * 1000).toLocaleString('zh-CN', { hour12: false }) : '—';
  const compact = (n: number | undefined) => n === undefined ? '—' : n.toLocaleString('zh-CN');
  const mib = (n: number | undefined) => n === undefined ? '—' : (n / 1048576).toFixed(1) + ' MiB';
  const videoURL = (bv: unknown) => 'https://www.bilibili.com/video/' + encodeURIComponent(String(bv));
  const evidence = (v: unknown) => {
    try { return (JSON.parse(String(v)) as string[]).join('、') || '—'; } catch { return '—'; }
  };
  const coverage = (r: Row) => Number(r.expected) > 0
    ? Math.min(100, Math.round((Number(r.primary_count) + Number(r.secondary_count)) * 100 / Number(r.expected))) + '%'
    : '—';

  async function request(url: string, data?: unknown): Promise<Response> {
    const response = await fetch('/api/' + url, data === undefined ? {} : {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-BiliGuard': '1' }, body: JSON.stringify(data)
    });
    if (!response.ok) {
      const body = await response.json().catch(() => ({}));
      throw new Error(body.error ?? ('请求失败（HTTP ' + response.status + '）'));
    }
    return response;
  }
  async function api<T>(url: string, data?: unknown): Promise<T> {
    return (await request(url,data)).json();
  }
  async function refreshDashboard() {
    const next = await api<Dashboard>('dashboard');
    const changed = !!dash && dash.account.mid !== next.account.mid;
    if (changed && selectableList) selected = [];
    dash = next;
    if (changed && view === 'protection') {
      rows = [];
      page = 0;
      await load();
    }
  }
  async function load() {
    const version = ++routeVersion;
    const current = view;
    if (current === 'settings') {
      await refreshDashboard();
      if (version === routeVersion && dash) settings = { ...dash.settings };
    } else if (current === 'scans' && showCompletedScans) {
      const next = await api<Row[]>('scans/completed?page=' + page);
      if (version === routeVersion) rows = next;
    } else if (['detections','candidates','black','follow','manual','protection','logs'].includes(current)) {
      if (current === 'protection' && !dash) await refreshDashboard();
      const query = new URLSearchParams({ page: String(page), mid: filter });
      if (current === 'detections') {
        query.set('verdict', detectionVerdict);
        if (legacyDetections) query.set('legacy','1');
        query.set('block', detectionBlock);
        for (const reason of selectedReasons) query.append('reason', reason);
      }
      if (current === 'black' && retainedOnly) query.set('retained','1');
      const next = await api<Row[]>('list/' + (current === 'logs' ? logKind : current) + '?' + query);
      if (version === routeVersion) {
        if ((current === 'candidates' || current === 'protection') && !next.length && page > 0) {
          page = 0;
          await load();
        } else {
          rows = next;
          if (current === 'protection' && dash?.account.logged) void loadProtectionNames(next, version, dash.account.mid);
        }
      }
    }
  }
  async function loadProtectionNames(data: Row[], version: number, owner: string) {
    const mids = [...new Set(data.filter(row => !row.name).map(row => String(row.mid)))];
    if (!mids.length) return;
    try {
      const names = await api<Record<string,string>>('protection/names', {owner, mids});
      if (version === routeVersion && dash?.account.mid === owner) {
        rows = rows.map(row => row.name || !names[String(row.mid)] ? row : {...row, name:names[String(row.mid)]});
      }
    } catch (e) {
      if (version === routeVersion && dash?.account.mid === owner) report(e);
    }
  }
  async function loadReasons() {
    const mid = filter;
    const archive = legacyDetections;
    const next = await api<ReasonOption[]>('detections/reasons?mid=' + encodeURIComponent(mid) + (archive?'&legacy=1':''));
    if (view === 'detections' && filter === mid && legacyDetections===archive) reasonOptions = next;
  }
  function updateDetectionFilters() {
    page = 0;
    void load().catch(report);
  }
  function selectReason(key: string) {
    if (selectedReasons.includes(key)) {
      selectedReasons = selectedReasons.filter(reason => reason !== key);
    } else {
      selectedReasons = [...selectedReasons, key];
    }
    updateDetectionFilters();
  }
  async function setScanSpeed(key: string) {
    await act(async () => {
      const speed = await api<ScanSpeed>('scans/speed', { key });
      await refreshDashboard();
      notice = '扫描速度已切换为「' + speed.label + '」。';
    });
  }
  function report(e: unknown) { error = e instanceof Error ? e.message : String(e); }
  function navigate(next: string, mid = '') {
    view = next;
    filter = mid;
    page = 0;
    selected = [];
    rows = [];
    results = [];
    retainedOnly = false;
    showCompletedScans = false;
    notice = '';
    error = '';
    if (next === 'detections') {
      reasonOptions = [];
      selectedReasons = [];
      legacyDetections = false;
      detectionVerdict = '';
      detectionBlock = '';
      void loadReasons().catch(report);
    }
    void load().catch(report);
    if (next === 'videos' && !videos.length) void findVideos('');
  }
  async function act(work: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = '';
    notice = '';
    try { await work(); } catch (e) { report(e); } finally { busy = false; }
  }
  async function findVideos(query: string) {
    await act(async () => {
      videos = await api<Video[]>('videos?q=' + encodeURIComponent(query));
      selected = [];
    });
  }
  async function enqueue() {
    await act(async () => {
      await api('scans', videos.filter(v => selected.includes(v.aid)));
      navigate('scans');
      notice = '所选视频已加入扫描队列。';
      await refreshDashboard();
    });
  }
  function select(id: string) {
    selected = selected.includes(id) ? selected.filter(s => s !== id) : [...selected, id];
  }
  function canSelectAccount(row: Row) {
    return view === 'black' || (view === 'protection' && row.kind === 'unblock') ||
      (view === 'candidates' && String(row.mid) !== dash?.account.mid
      && !row.followed && !row.manual && !row.protected);
  }
  function togglePageSelection(checked: boolean) {
    const ids = new Set(pageIDs);
    selected = checked ? [...new Set([...selected, ...ids])] : selected.filter(id => !ids.has(id));
  }
  async function selectAllAccounts() {
    await act(async () => {
      const list = view;
      const owner = dash?.account.mid;
      const onlyRetained = retainedOnly;
      const query = new URLSearchParams({owner:owner ?? ''});
      if (list === 'black' && onlyRetained) query.set('retained','1');
      const ids = await api<string[]>('selection/' + list + '?' + query);
      if (view !== list || dash?.account.mid !== owner || retainedOnly !== onlyRetained) return;
      selected = ids;
      notice = '已选中 ' + ids.length + ' 个可操作账号。';
    });
  }
  async function sync(kind: 'follow'|'black') {
    await act(async () => {
      try {
        await api('sync/' + kind, {});
        notice = '同步完成。';
        await load();
      } finally {
        await refreshDashboard();
      }
    });
  }
  async function applyRelation(action: 'block'|'unblock', ids: string[]) {
    const owner = dash?.account.mid;
    const keepProtected = protect;
    if (!window.confirm('确认' + statusLabel(action) + ' ' + ids.length + ' 个账号？')) return;
    await act(async () => {
      results = [];
      try {
        for (let start = 0; start < ids.length; start += 50) {
          const batch = ids.slice(start, start + 50);
          let response: Response;
          let processed: Result[];
          try {
            response = await request('relationships', { mids: batch, owner, action, protect: keepProtected, confirm: true });
            processed = await response.json();
          } catch (e) {
            const sent = new Set(batch);
            selected = selected.filter(id => !sent.has(id));
            throw new Error((e instanceof Error ? e.message : String(e)) + '。已停止后续批次，请在操作日志中核对本批结果。');
          }
          results = [...results, ...processed];
          const completed = new Set(processed.map(result => result.mid));
          selected = selected.filter(id => !completed.has(id));
          if (view === 'candidates' && action === 'block' && processed.some(result => result.status === 'verified')) {
            await load().catch(report);
          }
          if (processed.length < batch.length || response.headers.get('X-BiliGuard-Batch-Stopped') === '1') break;
        }
        if (results.length < ids.length) notice = '已处理 ' + results.length + ' 个账号，其余操作已停止。';
      } finally {
        await Promise.all([load().catch(report), refreshDashboard().catch(report)]);
      }
    });
  }
  async function changeProtection(mid: string, kind: string, add: boolean) {
    await act(async () => {
      await api('protection', { mid: mid.trim(), kind, add, note: add ? note : '' });
      if (add) { manualMID = ''; note = ''; }
      if (!add && kind === 'unblock') selected = selected.filter(id => id !== mid);
      await load();
      await refreshDashboard();
    });
  }
  async function removeSelectedProtections() {
    const owner = dash?.account.mid;
    const mids = [...selected];
    if (!owner || !mids.length || !window.confirm('解除所选 ' + mids.length + ' 个账号的取消拉黑保护？')) return;
    await act(async () => {
      const result = await api<{removed:number}>('protection/batch', {owner,mids,confirm:true});
      if (view === 'protection') {
        selected = [];
        await load();
        notice = '已解除 ' + result.removed + ' 项取消拉黑保护。';
      }
    });
  }
  async function setBlacklistRetention(row: Row) {
    await act(async () => {
      const retain = !row.retained;
      await api('blacklist/retention', { owner: dash?.account.mid, mid: String(row.mid), retain });
      if (retainedOnly && !retain) selected = selected.filter(id => id !== String(row.mid));
      await load();
      notice = retain ? '已加入保留拉黑名单。' : '已移出保留拉黑名单。';
    });
  }
  async function startQR() {
    await act(async () => {
      polling = false;
      clearTimeout(pollTimer);
      const response = await api<{image:string}>('login/qr', {});
      qr = 'data:image/png;base64,' + response.image;
      qrState = 'waiting';
      polling = true;
      pollTimer = setTimeout(poll, 1800);
    });
  }
  async function poll() {
    if (!polling) return;
    try {
      qrState = await api<string>('login/poll', {});
      if (!polling) return;
      if (qrState === 'logged' || qrState === 'expired') {
        polling = false;
        qr = '';
        await refreshDashboard();
      } else {
        pollTimer = setTimeout(poll, 2500);
      }
    } catch (e) { polling = false; report(e); }
  }
  function changePage(delta: number) {
    page += delta;
    rows = [];
    void load().catch(report);
  }
  function setScanHistory(completed: boolean) {
    showCompletedScans = completed;
    page = 0;
    rows = [];
    void load().catch(report);
  }
  onMount(() => {
    void refreshDashboard().catch(report);
    const refresh = setInterval(() => {
      const previous = dash;
      void refreshDashboard().then(async () => {
        if (!previous || !dash) return;
        const blacklistUpdated = previous.blocked !== dash.blocked || previous.black_synced !== dash.black_synced
          || previous.account.mid !== dash.account.mid;
        if (view === 'detections' && (blacklistUpdated || previous.failures !== dash.failures)) {
          await load();
        }
        if (view === 'candidates' && !busy && (blacklistUpdated || previous.candidates !== dash.candidates)) {
          await load();
          const owner = dash.account.mid;
          if (view === 'candidates' && dash.account.logged && selected.length) {
            const eligible = new Set(await api<string[]>('selection/candidates?owner=' + encodeURIComponent(owner)));
            if (view === 'candidates' && dash?.account.mid === owner) selected = selected.filter(id => eligible.has(id));
          }
        }
      }).catch(report);
    }, 8000);
    const events = new EventSource('/api/scan/events');
    events.onmessage = (event) => {
      const updated = JSON.parse(event.data) as Row[];
      if (view === 'scans' && showCompletedScans && page === 0 && !busy) {
        const activeIDs = new Set(updated.map(task => task.id));
        if (scans.some(task => !activeIDs.has(task.id))) void load().catch(report);
      }
      scans = updated;
    };
    return () => { clearInterval(refresh); events.close(); polling = false; clearTimeout(pollTimer); };
  });
</script>

<div class="shell">
  <aside class="sidebar">
    <a class="brand" href="#home" onclick={(e) => {e.preventDefault(); navigate('home');}}>
      <span class="brand-mark" aria-hidden="true"></span>
      <span>BiliGuard<small>评论管理工作台</small></span>
    </a>
    <nav aria-label="主导航">
      {#each groups as group}
        <div class="nav-group">
          <div class="nav-label">{group.label}</div>
          {#each group.items as item}
            <button class:current={view === item[0]} aria-current={view === item[0] ? 'page' : undefined} onclick={() => navigate(item[0])}>
              <span class="nav-icon" aria-hidden="true">{item[2]}</span>{item[1]}
            </button>
          {/each}
        </div>
      {/each}
    </nav>
    <div class="sidebar-foot"><span class="dot"></span> 仅本机访问</div>
  </aside>

  <main>
    <header class="topbar">
      <span>{groups.find(g => g.items.some(i => i[0] === view))?.label} <span class="separator">/</span> {heading}</span>
      <button class="account-button" onclick={() => navigate('login')}>
        {#if dash?.account.logged && dash.account.face}<img class="avatar" src={dash.account.face} alt="">{:else}<span class="avatar placeholder">B</span>{/if}
        <span>{dash?.account.logged ? dash.account.name : dash?.account.expired ? '登录已失效' : '登录 B 站'}</span>
      </button>
    </header>

    <section class="content">
      <div class="page-head"><div><h1>{heading}</h1><p>{descriptions[view]}</p></div>
        {#if view === 'home'}<button class="primary" onclick={() => navigate('videos')}>搜索视频</button>{/if}
      </div>
      {#if error}<div class="notice bad" role="alert">{error}</div>{/if}
      {#if notice}<div class="notice good" role="status">{notice}</div>{/if}

      {#if view === 'home'}
        <div class="overview">
          <div class="account-panel">
            <div class="panel-top"><span>账号与关注保护</span><span class="chip" class:safe={dash?.follow.complete}><i class="dot"></i>{dash?.follow.complete ? '关注快照有效' : '拉黑保护已生效'}</span></div>
            <h2>{dash?.account.logged ? dash.account.name : dash?.account.expired ? '登录已失效' : '尚未登录 B 站'}</h2>
            <p>{dash?.account.logged ? 'UID ' + dash.account.mid : '登录后同步你的关注名单。'}</p>
            <div class="account-meta"><div><small>自动拉黑</small><strong>{dash?.settings.automatic && dash.follow.complete && dash.account.logged ? '已启用' : '已停用'}</strong></div><div><small>最近完整同步</small><strong>{date(dash?.follow.last)}</strong></div></div>
            <div class="panel-actions">
              <button class="primary" disabled={busy} onclick={() => dash?.account.logged ? sync('follow') : navigate('login')}>{dash?.account.logged ? '同步关注名单' : '扫码登录'}</button>
              {#if dash?.account.logged}<button class="secondary" onclick={() => navigate('follow')}>查看白名单</button>{/if}
            </div>
            {#if dash?.follow.error}<div class="notice bad">{dash.follow.error}</div>{/if}
          </div>
          <div class="numbers">
            <div class="metric"><small>关注白名单</small><strong>{compact(dash?.whitelist)}</strong><span>手动白名单 {compact(dash?.manual)} 人</span></div>
            <div class="metric"><small>已检测账号</small><strong>{compact(dash?.detected)}</strong><span>候选 {compact(dash?.candidates)} 人</span></div>
            <div class="metric"><small>已拉黑账号</small><strong>{compact(dash?.blocked)}</strong><span>B 站黑名单快照</span></div>
            <div class="metric"><small>失败或待核验</small><strong>{compact(dash?.failures)}</strong><button class="link" onclick={() => { logKind='actions'; navigate('logs'); }}>查看关系操作</button></div>
          </div>
        </div>
        <div class="lower">
          <div class="panel">
            <div class="panel-top"><h2>扫描队列</h2><button class="link" onclick={() => navigate('scans')}>全部任务</button></div>
            {#if scans.length}
              {#each scans.slice(0,4) as r}
                <div class="queue-line"><span>{r.title}</span><span class="chip" class:safe={r.status === 'done'}>{statusLabel(r.status)}</span></div>
              {/each}
            {:else}
              <div class="empty"><span class="empty-icon" aria-hidden="true">≋</span><strong>还没有扫描任务</strong><span>从热门视频或搜索结果中选择视频加入队列。</span></div>
            {/if}
          </div>
          <div class="panel resources">
            <div class="panel-top"><h2>运行资源</h2></div>
            <dl><div><dt>进程 CPU（单核为 100%）</dt><dd>{dash ? dash.cpu.toFixed(1) + '%' : '—'}</dd></div><div><dt>Go 内存</dt><dd>{mib(dash?.memory)}</dd></div><div><dt>数据库</dt><dd>{mib(dash?.db_size)}</dd></div><div><dt>运行中 / 排队</dt><dd>{compact(dash?.running)} / {compact(dash?.queued)}</dd></div></dl>
          </div>
        </div>
      {:else if view === 'videos'}
        <form class="toolbar panel" onsubmit={(e) => { e.preventDefault(); void findVideos(search); }}>
          <input aria-label="视频搜索" placeholder="关键词、BV / AV 号或视频链接" bind:value={search}>
          <button class="primary" disabled={busy}>搜索</button>
          <button class="secondary" type="button" disabled={busy} onclick={() => {search = ''; void findVideos('');}}>热门</button>
        </form>
        <div class="panel table-panel">
          <div class="panel-top"><h2>{search ? '搜索结果' : '热门视频'}</h2><button class="primary" disabled={busy || !selected.length} onclick={enqueue}>加入队列（{selected.length}）</button></div>
          <div class="table-scroll"><table><thead><tr><th><label class="check"><input type="checkbox" checked={allPageSelected} indeterminate={somePageSelected && !allPageSelected} disabled={busy || !pageIDs.length} onchange={(e) => togglePageSelection(e.currentTarget.checked)}>全选</label></th><th>视频</th><th>UP 主 MID</th><th>发布时间</th><th>参考评论数</th></tr></thead><tbody>
          {#each videos as v (v.aid)}
            <tr><td><input type="checkbox" aria-label={'选择 ' + v.title} disabled={busy} checked={selectedSet.has(v.aid)} onchange={() => select(v.aid)}></td><td><a href={videoURL(v.bvid)} target="_blank" rel="noreferrer">{v.title}</a><small> {v.bvid} · av{v.aid}</small></td><td>{v.mid}</td><td>{date(v.published)}</td><td>{v.expected || '—'}</td></tr>
          {/each}</tbody></table></div>
          {#if !videos.length}<div class="empty">暂无视频结果。</div>{/if}
        </div>
      {:else if view === 'scans'}
        <div class="panel toolbar">
          <div class="grow"><strong>扫描速度</strong><small>当前 {dash?.scan_speed.label ?? '—'} · 并发 {dash?.scan_speed.workers ?? '—'} 个任务 · 请求间隔 {dash?.scan_speed.interval_ms ?? '—'} 毫秒</small></div>
          <div class="panel-actions" role="group" aria-label="扫描速度档位">
            {#each dash?.scan_speeds ?? [] as speed (speed.key)}
              <button class={dash?.scan_speed.key === speed.key ? 'primary' : 'secondary'} aria-pressed={dash?.scan_speed.key === speed.key} disabled={busy}
                title={speed.workers + ' 个并发任务，间隔 ' + speed.interval_ms + ' 毫秒'} onclick={() => setScanSpeed(speed.key)}>{speed.label}</button>
            {/each}
            <button class="link" onclick={() => navigate('settings')}>自定义</button>
          </div>
        </div>
        <div class="panel toolbar">
          <div class="grow">
            <strong>B 站综合热门榜自动扫描</strong>
            <small>{dash?.ranking.message || '按榜单顺序使用空闲并发名额，上一批结束后再补下一批。'}</small>
            {#if dash?.ranking.enabled && dash.ranking.next}<small>下次最早刷新 {date(dash.ranking.next)}</small>{/if}
          </div>
          <button class={dash?.ranking.enabled ? 'secondary' : 'primary'} disabled={busy || !dash} onclick={() => act(async () => {
            const enabled = !dash?.ranking.enabled;
            await api('scans/ranking', { enabled });
            await refreshDashboard();
            notice = enabled ? '已启用热门榜自动扫描。' : '已停止加入和启动榜单任务。正在运行的任务会继续。';
          })}>{dash?.ranking.enabled ? '关闭自动扫描' : '开启自动扫描'}</button>
        </div>
        <div class="panel table-panel">
          <div class="panel-top">
            <div class="panel-actions" role="group" aria-label="扫描任务状态">
              <button class={!showCompletedScans ? 'primary' : 'secondary'} aria-pressed={!showCompletedScans} onclick={() => setScanHistory(false)}>扫描队列</button>
              <button class={showCompletedScans ? 'primary' : 'secondary'} aria-pressed={showCompletedScans} onclick={() => setScanHistory(true)}>已完成</button>
            </div>
          </div>
          <div class="table-scroll"><table><thead><tr><th>视频</th><th>状态</th><th>一级 / 二级</th><th>已完成楼层</th><th>覆盖率估计</th><th>操作</th></tr></thead><tbody>
          {#each shownScans as r (r.id)}
            <tr><td>{r.title}<small>{r.bvid}{r.origin === 'ranking' ? ' · 综合热门榜' : ''}</small></td><td><span class="chip" class:safe={r.status === 'done'}>{statusLabel(r.status)}</span>{#if r.status === 'done'}<small>{date(r.updated)}</small>{/if}{#if r.error}<small>{r.error}</small>{/if}</td><td>{r.primary_count} / {r.secondary_count}</td><td>{r.threads_done} / {r.threads}</td><td>{coverage(r)}{#if Number(r.missing_replies) > 0}<small>二级回复少于参考数 {r.missing_replies} 条</small>{/if}</td><td>
              {#if r.status !== 'done'}<button class="secondary" disabled={busy} onclick={() => act(async () => { await api('scans/' + r.id + '/' + (r.status === 'queued' || r.status === 'running' ? 'pause' : 'resume'), {}); })}>{r.status === 'running' || r.status === 'queued' ? '暂停' : '继续'}</button>{/if}
              <button class="link" disabled={busy} onclick={() => {
                if (!window.confirm('移除「' + r.title + '」的任务记录？已采集的评论会保留。')) return;
                void act(async () => {
                  await api('scans/' + r.id + '/remove', {});
                  scans = scans.filter(task => task.id !== r.id);
                  if (view === 'scans' && showCompletedScans) {
                    if (rows.length === 1 && page > 0) page--;
                    await load();
                  }
                  await refreshDashboard();
                });
              }}>移除</button>
            </td></tr>
          {/each}</tbody></table></div>
          {#if !shownScans.length}<div class="empty">{showCompletedScans ? '暂无已完成记录。' : '暂无待处理的扫描任务。'}</div>{/if}
          {#if showCompletedScans}
            <div class="table-foot pagination"><button class="secondary" disabled={page === 0 || busy} onclick={() => changePage(-1)}>上一页</button><span>第 {page + 1} 页</span><button class="secondary" disabled={shownScans.length < 50 || busy} onclick={() => changePage(1)}>下一页</button></div>
          {/if}
          <div class="table-foot">覆盖率按实际取得的唯一评论数与 B 站参考总数估算。已到末页的楼层会保留实际取得的评论和计数差额。</div>
        </div>
      {:else if view === 'login'}
        <div class="panel login-panel">
          <h2>{dash?.account.logged ? dash.account.name : '扫码登录'}</h2>
          {#if dash?.account.logged}<p>UID {dash.account.mid}</p>{/if}
          {#if qr}<img class="qr" src={qr} width="220" height="220" alt="使用哔哩哔哩客户端扫描此二维码">{/if}
          {#if qrState}<p aria-live="polite">{statusLabel(qrState)}</p>{/if}
          <div class="panel-actions">
            <button class="primary" disabled={busy} onclick={startQR}>{qr || dash?.account.logged ? '重新生成二维码' : '生成二维码'}</button>
            {#if dash?.account.logged || dash?.account.expired}<button class="secondary" disabled={busy} onclick={() => act(async () => {
              polling = false; clearTimeout(pollTimer); qr = ''; qrState = '';
              await api('logout', {}); await refreshDashboard();
            })}>退出本地登录</button>{/if}
          </div>
        </div>
      {:else if view === 'rules'}
        <EnginePanel call={api} />
      {:else if view === 'debug'}
        <RuleDebug call={api} initialID={debugID} />
      {:else if view === 'settings'}
        <div class="split">
          <form class="panel form" onsubmit={(e) => {e.preventDefault(); void act(async () => {
            await api('settings', {...settings, owner: dash?.account.mid, rotate_blacklist: dash?.account.logged ? settings.rotate_blacklist : undefined, risk_accepted: riskAccepted});
            await refreshDashboard(); notice = '设置已保存。';
          });}}>
            <h2>同步与扫描</h2>
            <button type="button" class="link" onclick={() => navigate('rules')}>Cleaner 规则与历史复查</button>
            <label>关注同步间隔（分钟）<input type="number" min="1" max="1440" bind:value={settings.sync_minutes} required></label>
            <label>B 站请求间隔（毫秒）<input type="number" min="500" max="10000" bind:value={settings.interval_ms} required></label>
            <label>扫描任务并发<input type="number" min="1" max="4" bind:value={settings.workers} required></label>
            <label>取消关注冷却（小时）<input type="number" min="1" max="720" bind:value={settings.unfollow_hours} required></label>
            <label>拉黑复核方式<select bind:value={settings.automatic}><option value={0}>人工复核 · 确认后拉黑</option><option value={1}>自动拉黑 · 候选无需人工确认</option></select></label>
            {#if settings.automatic === 1}
              <div class="notice bad">B 站的实时核验和拉黑是两次请求。若关注状态在两次请求之间变化，仍可能误拉黑。程序重启或重新登录后，自动模式会关闭。</div>
              <label class="check"><input type="checkbox" bind:checked={riskAccepted} required>我了解并接受上述风险</label>
            {/if}
            <label class="check"><input type="checkbox" checked={settings.rotate_blacklist === 1} disabled={!dash?.account.logged} onchange={e => {settings.rotate_blacklist = e.currentTarget.checked ? 1 : 0}}>黑名单满后自动腾位</label>
            <small>新拉黑遇到 B 站黑名单上限时，取消拉黑时间最早的一项，再重试一次。保留拉黑名单中的账号会被跳过。</small>
            <button class="primary" disabled={busy}>保存设置</button>
          </form>
          <div class="panel"><h2>数据库备份</h2><p>运行期间每 24 小时生成一份 SQLite 快照，也可以立即备份。</p><button class="secondary" disabled={busy} onclick={() => act(async () => {await api('backup', {}); notice = '备份已写入数据目录的 backups 文件夹。';})}>立即备份</button></div>
        </div>
      {:else}
        {#if view === 'follow'}<div class="panel toolbar">
          <div class="grow"><strong>{dash?.follow.complete ? '关注快照完整' : '关注快照 ' + statusLabel(dash?.follow.status)}</strong><small>已保存 {compact(dash?.follow.count)} 人 · 本次报告 {compact(dash?.follow.expected)} 人 · 最近完整同步 {date(dash?.follow.last)}{dash?.follow.error ? ' · ' + dash.follow.error : ''}</small></div><button class="primary" disabled={busy || (!dash?.account.logged && !dash?.account.expired)} onclick={() => sync('follow')}>立即同步</button>
        </div>{/if}
        {#if view === 'manual'}<form class="panel toolbar" onsubmit={(e) => {e.preventDefault(); void changeProtection(manualMID,'manual',true);}}>
          <input aria-label="账号 MID" placeholder="账号 MID" inputmode="numeric" pattern="[0-9]+" required bind:value={manualMID}><input aria-label="备注" placeholder="备注（可选）" bind:value={note}><button class="primary" disabled={busy || !dash?.account.logged}>加入白名单</button>
        </form>{/if}
        {#if view === 'protection'}<div class="panel toolbar">
          <span class="grow">批量选择适用于取消拉黑豁免。</span>
          <button class="secondary" disabled={busy || !dash?.account.logged} onclick={selectAllAccounts}>全选所有页的取消拉黑保护</button>
          <button class="secondary" disabled={busy || !selected.length} onclick={() => {selected = []}}>清空选择</button>
          <button class="danger" disabled={busy || !selected.length || !dash?.account.logged} onclick={removeSelectedProtections}>解除所选保护（{selected.length}）</button>
        </div>{/if}
        {#if view === 'black' || view === 'candidates'}<div class="panel toolbar">
          {#if view === 'black'}<button class="secondary" disabled={busy || !dash?.account.logged} onclick={() => sync('black')}>同步 B 站黑名单</button><label class="check grow"><input type="checkbox" bind:checked={protect}>取消拉黑后加入豁免</label>
            <label class="check"><input type="checkbox" bind:checked={retainedOnly} disabled={busy} onchange={() => {page = 0; selected = []; rows = []; void load().catch(report)}}>仅看保留拉黑</label>
          {:else}<span class="grow">{dash?.follow.complete ? '关注快照有效' : '关注快照待核验，暂停拉黑'}</span>{/if}
          <button class="secondary" disabled={busy || !dash?.account.logged} onclick={selectAllAccounts}>全选所有页</button>
          <button class="secondary" disabled={busy || !selected.length} onclick={() => {selected = []}}>清空选择</button>
          <button class={view === 'candidates' ? 'danger' : 'primary'} disabled={busy || !selected.length || !dash?.account.logged || (view === 'candidates' && !dash?.follow.complete)} onclick={() => applyRelation(view === 'candidates' ? 'block' : 'unblock',selected)}>{view === 'candidates' ? '拉黑所选' : '取消所选拉黑'}（{selected.length}）</button>
        </div>{/if}
        {#if view === 'detections'}
          <div class="panel detection-filters">
            <div class="filter-row">
              <label>判定结果
                <select value={detectionVerdict} onchange={(e) => {detectionVerdict = e.currentTarget.value; updateDetectionFilters();}}>
                  <option value="">全部判定</option>
                  {#each ['AI_CONFIRMED','AI_LIKELY','UNCERTAIN','WEAK_MATCH','NO_EVIDENCE','HUMAN_ORIGINAL'] as verdict}
                    <option value={verdict}>{statusLabel(verdict)}</option>
                  {/each}
                </select>
              </label>
              <label>拉黑状态
                <select value={detectionBlock} onchange={(e) => {detectionBlock = e.currentTarget.value; updateDetectionFilters();}}>
                  <option value="">全部状态</option><option value="blocked">已拉黑</option><option value="unblocked">未拉黑</option><option value="unknown">未核验</option>
                </select>
              </label>
              <details class="reason-filters">
                <summary>判定理由{selectedReasons.length ? '（已选 ' + selectedReasons.length + ' 项）' : '（全部）'}</summary>
                <div class="reason-options">
                  <small>显示命中任一所选理由的评论。</small>
                  {#each reasonOptions as reason (reason.key)}
                    <label class="check"><input type="checkbox" checked={selectedReasons.includes(reason.key)} onchange={() => selectReason(reason.key)}>{reason.label}<span>{reason.count}</span></label>
                  {:else}
                    <small>暂无理由记录。</small>
                  {/each}
                  {#if selectedReasons.length}
                    <button class="link" onclick={() => {selectedReasons = []; updateDetectionFilters();}}>清空理由筛选</button>
                  {/if}
                </div>
              </details>
            </div>
            <div class="filter-footer">
              <div class="grow"><strong>{dash?.settings.automatic ? '自动拉黑' : '人工复核'}</strong><small>{dash?.black_synced ? '黑名单同步于 ' + date(dash.black_synced) : '同步黑名单后可筛选未拉黑账号。'}</small></div>
              <button class="secondary" disabled={busy || !dash?.account.logged} onclick={() => sync('black')}>同步黑名单</button>
              <button class="secondary" onclick={() => navigate('settings')}>切换复核方式</button>
            </div>
            <div class="filter-footer">
              <label class="check"><input type="checkbox" bind:checked={legacyDetections} onchange={()=>{
                selectedReasons=[];detectionVerdict='';updateDetectionFilters();void loadReasons().catch(report);
              }}>查看旧版判定</label>
              <button class="link" onclick={() => navigate('rules')}>用 Cleaner 复查历史评论</button>
            </div>
            {#if filter}<div class="filter-footer"><span class="grow">账号 MID {filter}</span><button class="link" onclick={() => navigate('detections')}>查看全部账号</button></div>{/if}
          </div>
        {/if}
        {#if view === 'logs'}<div class="panel toolbar">
          <button class={logKind === 'logs' ? 'primary' : 'secondary'} onclick={() => {logKind='logs';navigate('logs');}}>操作日志</button>
          <button class={logKind === 'actions' ? 'primary' : 'secondary'} onclick={() => {logKind='actions';navigate('logs');}}>关系操作</button>
        </div>{/if}
        {#if results.length}<div class="panel"><h2>本批操作结果</h2>{#each results as v}<div class="queue-line"><span>{v.mid} · {statusLabel(v.status)}</span><span>{v.detail}</span></div>{/each}</div>{/if}
        <div class="panel table-panel"><div class="table-scroll"><table>
          <thead><tr>
          {#if view === 'detections'}<th>视频与评论</th><th>账号</th><th>分类</th><th>理由与证据</th><th>拉黑状态</th>
          {:else if view === 'logs'}<th>时间</th><th>操作</th><th>详情</th>{#if logKind === 'actions'}<th>处理</th>{/if}
          {:else}
            {#if selectableList}<th><label class="check"><input type="checkbox" checked={allPageSelected} indeterminate={somePageSelected && !allPageSelected} disabled={busy || !pageIDs.length} onchange={(e) => togglePageSelection(e.currentTarget.checked)}>全选本页</label></th>{/if}
            <th>账号</th><th>{view === 'candidates' ? '证据' : view === 'follow' ? '关注时间' : view === 'black' ? '时间与来源' : view === 'manual' ? '备注' : '保护来源'}</th><th>状态或操作</th>
          {/if}
          </tr></thead>
          <tbody>{#each rows as r}
          <tr>
          {#if view === 'detections'}
            <td><a href={videoURL(r.bvid) + '?comment_on=' + r.rpid} target="_blank" rel="noreferrer">{r.bvid}</a><small>评论 {r.rpid} · {date(r.posted)}</small><div class="comment">{r.body}</div><button class="link" onclick={()=>{debugID=String(r.rpid);navigate('debug')}}>调试此评论</button></td>
            <td>{r.name}<small>MID {r.mid}</small></td><td><span class="chip" class:hit={r.class === 'AI_CONFIRMED' || r.class === 'AI_LIKELY'}>{statusLabel(r.class)}</span></td>
            <td>{r.reason}<small>规则 {evidence(r.rules)}<br>关键词 {evidence(r.keywords)}<br>{date(r.detected)}</small><small>{r.stale?'旧判定 · 待复查':'规则版本 '+r.rule_version}{r.score!=null?' · 规则分 '+r.score:''}</small></td>
            <td><div class="detection-action">
              <span class="chip">{r.block_state === 'unknown' ? '未核验' : statusLabel(r.block_state)}</span>
              {#if r.protection}<small>{statusLabel(r.protection)}</small>
              {:else if !r.stale && r.block_state !== 'blocked'}
                <button class="secondary" disabled={busy || !dash?.account.logged || !dash.follow.complete} onclick={() => applyRelation('block',[String(r.mid)])}>拉黑账号</button>
              {/if}
            </div></td>
          {:else if view === 'logs'}
            <td>{date(r.time)}</td><td>{statusLabel(r.action)}{#if r.mid}<small>MID {r.mid} · {statusLabel(r.status)}</small>{/if}</td><td>{r.detail}</td>
            {#if logKind === 'actions'}<td>{#if ['unknown','failed','pending'].includes(String(r.status))}<button class="secondary" disabled={busy} onclick={() => applyRelation(r.action === 'block' ? 'block' : 'unblock',[String(r.mid)])}>核验或重试</button>{/if}</td>{/if}
          {:else}
            {#if selectableList}<td><input type="checkbox" aria-label={'选择账号 ' + r.mid} disabled={busy || !canSelectAccount(r)} checked={selectedSet.has(String(r.mid)) && canSelectAccount(r)} onchange={() => select(String(r.mid))}></td>{/if}
            <td><div class="user">{#if r.face}<img class="avatar" src={String(r.face)} alt="" loading="lazy">{/if}<div>{r.name || (view === 'protection' ? '用户名未获取' : 'MID ' + r.mid)}<small>{view === 'protection' ? 'UID ' : ''}{r.mid}</small></div></div></td>
            {#if view === 'candidates'}
              <td><button class="link" onclick={() => navigate('detections',String(r.mid))}>{r.hits} 条评论 · {r.videos} 个视频</button></td>
              <td><span class="chip" class:safe={!!(r.followed || r.manual || r.protected)}>{r.followed ? '已关注' : r.manual ? '手动白名单' : r.protected ? '保护中' : '待处理'}</span>
                {#if canSelectAccount(r)}<button class="link" disabled={busy || !dash?.account.logged || !dash.follow.complete} onclick={() => applyRelation('block',[String(r.mid)])}>拉黑</button>{/if}
              </td>
            {:else if view === 'black'}
              <td>{date(r.since)}{#if r.bvid}<small><a href={videoURL(r.bvid)} target="_blank" rel="noreferrer">{r.bvid}</a> · 评论 {r.rpid}</small><div class="comment">{r.body}</div><small>{r.reason}</small>{/if}</td>
              <td>
                {#if r.retained}<span class="chip safe">保留拉黑</span>{/if}
                <div class="panel-actions">
                  <button class="secondary" disabled={busy || !dash?.account.logged} onclick={() => setBlacklistRetention(r)}>{r.retained ? '移出保留名单' : '保留拉黑'}</button>
                  <button class="secondary" disabled={busy || !dash?.account.logged} onclick={() => applyRelation('unblock',[String(r.mid)])}>取消拉黑</button>
                </div>
              </td>
            {:else if view === 'follow'}
              <td>{date(r.followed)}</td><td><span class="chip safe">已保护</span><small>同步于 {date(r.synced)}</small></td>
            {:else if view === 'manual'}
              <td>{r.note || '—'}<small>{date(r.created)}</small></td><td><button class="secondary" disabled={busy} onclick={() => changeProtection(String(r.mid),'manual',false)}>移除</button></td>
            {:else}
              <td>{r.kind === 'unblock' ? '取消拉黑豁免' : statusLabel(r.kind)}<small>{r.kind === 'unblock' ? '长期保护' : '到期 ' + date(r.until)}</small></td>
              <td><button class="secondary" disabled={busy} onclick={() => {if (window.confirm('解除该账号的保护？')) void changeProtection(String(r.mid),String(r.kind),false);}}>解除保护</button></td>
            {/if}
          {/if}
          </tr>{/each}</tbody>
        </table></div>
        {#if !rows.length}<div class="empty">暂无记录。</div>{/if}
        <div class="table-foot pagination"><button class="secondary" disabled={page === 0 || busy} onclick={() => changePage(-1)}>上一页</button><span>第 {page + 1} 页</span><button class="secondary" disabled={rows.length < 50 || busy} onclick={() => changePage(1)}>下一页</button></div></div>
      {/if}
    </section>
  </main>
</div>
