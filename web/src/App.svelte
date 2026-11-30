<script lang="ts">
  import { onMount } from 'svelte';
  import RuleDebug from './RuleDebug.svelte';
  import EnginePanel from './EnginePanel.svelte';

  type Row = Record<string, string | number | boolean | null>;
  type Settings = { sync_minutes: number; interval_ms: number; workers: number; unfollow_hours: number; automatic: number; rotate_blacklist: number };
  type ScanSpeed = { key: string; label: string; workers: number; interval_ms: number };
  type ReasonOption = { key: string; label: string; count: number };
  type Dashboard = {
    account: { mid: string; name: string; face: string; logged: boolean; expired: boolean; cookie_error?:string };
    follow: { status: string; last: number; count: number; expected: number; complete: boolean; error: string };
    whitelist: number; manual: number; detected: number; candidates: number; blocked: number; black_synced: number; failures: number;
    queued: number; running: number; cpu: number; memory: number; db_size: number; settings: Settings;
    ranking: { enabled: boolean; next: number; message: string; region:number };
    scan_speed: ScanSpeed;
    scan_speeds: ScanSpeed[];
    scan_alert: string;
  };
  type Video = { aid: string; bvid: string; title: string; mid: string; published: number; expected: number; uploader?:string; scanned?:boolean };
  type Result = { mid: string; status: string; detail: string };
  type Tracking = { uploader:string;mode:string;next:number;message:string };
  type BackupFile = {name:string;size:number;time:number;type:string};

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
  let uploaderSearch = $state('');
  let videoQuery = $state('');
  let activeUploader = $state('');
  let videoPage = $state(1);
  let videoPages = $state(1);
  let videoSource = $state<'videos'|'dynamic'>('videos');
  let dynamicCursors = $state(['']);
  let nextDynamic = $state('');
  let tracking = $state<Tracking>();
  let trackedUploader = $state('');
  let trackMode = $state('both');
  let backupFiles = $state<BackupFile[]>([]);
  let notice = $state('');
  let error = $state('');
  let busy = $state(false);
  let page = $state(0);
  let total = $state(0);
  let pageEntry = $state(1);
  let listKeyword = $state('');
  let queryText = $state('');
  let sortOrder = $state('');
  let reviewed = $state(false);
  let importText = $state('');
  let batch = $state<{done:number; total:number; stopped:boolean}>();
  let logKind = $state('logs');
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
  const selectableList = $derived(['black','candidates','protection','detections'].includes(view));
  const totalPages = $derived(Math.max(1,Math.ceil(total / 50)));
  const shownScans = $derived(showCompletedScans ? rows : scans);
  const pageIDs = $derived(view === 'videos' ? videos.map(video => video.aid)
    : rows.filter(row => canSelectAccount(row)).map(row => String(row.mid)));
  const allPageSelected = $derived(pageIDs.length > 0 && pageIDs.every(id => selectedSet.has(id)));
  const somePageSelected = $derived(pageIDs.some(id => selectedSet.has(id)));
  const statusLabel = (s: unknown) => names[String(s)] ?? String(s ?? '—');
  const date = (n: unknown) => Number(n) ? new Date(Number(n) * 1000).toLocaleString('zh-CN', { hour12: false }) : '—';
  const compact = (n: number | undefined) => n === undefined ? '—' : n.toLocaleString('zh-CN');
  const mib = (n: number | undefined) => n === undefined ? '—' : (n / 1048576).toFixed(1) + ' MiB';
  const videoURL = (bv: unknown) => /^动态 \d+$/.test(String(bv)) ? 'https://www.bilibili.com/opus/' + String(bv).slice(3) : 'https://www.bilibili.com/video/' + encodeURIComponent(String(bv));
  const profileURL = (mid: unknown) => 'https://space.bilibili.com/' + encodeURIComponent(String(mid));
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
      const [, files] = await Promise.all([refreshDashboard(),api<BackupFile[]>('backups')]);
      if (version === routeVersion && dash) {
        settings = { ...dash.settings };
        backupFiles = files;
      }
    } else if (current === 'scans' && showCompletedScans) {
      const response = await request('scans/completed?page=' + page);
      const next = await response.json() as Row[];
      if (version === routeVersion) {
        total = Number(response.headers.get('X-Total-Count') ?? 0);
        const lastPage = Math.max(0,Math.ceil(total/50)-1);
        if (!next.length && page>lastPage) {
          page=lastPage;
          pageEntry=page+1;
          await load();
        } else {
          rows = next;
          saveRouteState();
        }
      }
    } else if (current === 'scans') {
      const state = await api<Tracking>('scans/tracking');
      if (version === routeVersion) {
        tracking = state;
        trackedUploader = state.uploader;
        trackMode = state.mode || 'both';
      }
    } else if (['detections','candidates','black','follow','manual','protection','logs'].includes(current)) {
      if (current === 'protection' && !dash) await refreshDashboard();
      const response = await request('list/' + (current === 'logs' ? logKind : current) + '?' + listQuery());
      const next = await response.json() as Row[];
      if (version === routeVersion) {
        total = Number(response.headers.get('X-Total-Count') ?? 0);
        const lastPage = Math.max(0,Math.ceil(total/50)-1);
        if (!next.length && page > lastPage) {
          page = lastPage;
          pageEntry = page + 1;
          await load();
        } else {
          rows = next;
          saveRouteState();
          if (['protection','manual'].includes(current) && dash?.account.logged) void loadProtectionNames(next, version, dash.account.mid, current);
        }
      }
    }
  }
  function saveRouteState() {
    const params=listQuery();
    params.delete('mid');
    for (const [key,value] of [...params]) {
      if (!value || (key==='page'&&value==='0')) params.delete(key);
    }
    if (view==='scans'&&showCompletedScans)params.set('completed','1');
    if (view==='logs'&&logKind==='actions')params.set('kind','actions');
    const base='#'+view+(view==='detections'&&filter?'/'+filter:'');
    history.replaceState(null,'',base+(params.size?'?'+params:''));
  }
  function listQuery() {
    const query = new URLSearchParams({page:String(page),mid:filter,q:listKeyword,sort:sortOrder});
    if (view === 'detections') {
      query.set('verdict',detectionVerdict);
      query.set('block',detectionBlock);
      if (legacyDetections) query.set('legacy','1');
      for (const reason of selectedReasons) query.append('reason',reason);
    }
    if (view === 'black' && retainedOnly) query.set('retained','1');
    if (view === 'candidates' && reviewed) query.set('reviewed','1');
    return query;
  }
  function exportURL(format: string) {
    const query = listQuery();
    query.set('format',format);
    return '/api/list/' + view + '?' + query;
  }
  async function loadProtectionNames(data: Row[], version: number, owner: string, scope: string) {
    const mids = [...new Set(data.filter(row => !row.name).map(row => String(row.mid)))];
    if (!mids.length) return;
    try {
      const names = await api<Record<string,string>>('protection/names', {owner, mids, scope});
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
    pageEntry = 1;
    selected = [];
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
  function navigate(next: string, mid = '', updateURL = true, params = new URLSearchParams()) {
    if (updateURL) {
      const hash = '#' + next + (mid ? '/' + encodeURIComponent(mid) : '') + (next === 'debug' && debugID ? '/' + encodeURIComponent(debugID) : '');
      if (location.hash !== hash) history.pushState(null,'',hash);
    }
    view = next;
    filter = mid;
    page = Math.min(100000,Math.max(0,Math.trunc(Number(params.get('page'))||0)));
    pageEntry = page+1;
    total = 0;
    listKeyword = params.get('q') ?? '';
    queryText = listKeyword;
    sortOrder = params.get('sort') ?? '';
    reviewed = next==='candidates' && params.get('reviewed')==='1';
    importText = '';
    note = '';
    selected = [];
    rows = [];
    if (!batch) results = [];
    retainedOnly = next==='black'&&params.get('retained')==='1';
    showCompletedScans = next==='scans'&&params.get('completed')==='1';
    if (!updateURL&&next==='logs') logKind=params.get('kind')==='actions'?'actions':'logs';
    notice = '';
    error = '';
    if (next === 'detections') {
      reasonOptions = [];
      selectedReasons = params.getAll('reason').slice(0,50);
      legacyDetections = params.get('legacy')==='1';
      detectionVerdict = params.get('verdict') ?? '';
      detectionBlock = params.get('block') ?? '';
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
  async function findVideos(query: string, nextPage = 1, uploader = '') {
    await act(async () => {
      const params = new URLSearchParams({q:query,page:String(nextPage),uploader});
      const response = await request('videos?' + params);
      videoSource = 'videos';
      videos = await response.json() as Video[];
      videoPages = Number(response.headers.get('X-Total-Pages') ?? 1);
      videoPage = nextPage;
      videoQuery = query;
      activeUploader = uploader;
      selected = [];
    });
  }
  async function findDynamics(uploader: string, nextPage = 1) {
    await act(async () => {
      const params = new URLSearchParams({uploader,cursor:nextPage === 1 ? '' : dynamicCursors[nextPage - 1] ?? ''});
      const data = await api<{items:Video[];next:string}>('dynamics?'+params);
      videoSource = 'dynamic';
      activeUploader = uploader;
      videoPage = nextPage;
      if (nextPage === 1) dynamicCursors = [''];
      dynamicCursors[nextPage] = data.next;
      nextDynamic = data.next;
      videos = data.items;
      selected = [];
    });
  }
  async function saveTracking(mode: string) {
    await act(async () => {
      tracking = await api<Tracking>('scans/tracking',{uploader:trackedUploader.trim(),mode});
      notice = mode ? '已保存 UP 主追扫设置。' : '已停止追扫。';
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
      (view === 'detections' && !row.stale && !row.protection && row.block_state !== 'blocked') ||
      (view === 'candidates' && !reviewed && String(row.mid) !== dash?.account.mid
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
      const query = listQuery();
      query.set('owner',owner ?? '');
      if (list === 'black' && onlyRetained) query.set('retained','1');
      if (list === 'detections') query.set('selection','1');
      const ids = await api<string[]>((list === 'detections' ? 'list/' : 'selection/') + list + '?' + query);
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
      batch = {done:0,total:ids.length,stopped:false};
      try {
        for (const id of ids) {
          if (batch.stopped) break;
          let response: Response;
          let processed: Result[];
          try {
            response = await request('relationships', { mids: [id], owner, action, protect: keepProtected, confirm: true });
            processed = await response.json();
          } catch (e) {
            selected = selected.filter(mid => mid !== id);
            throw new Error((e instanceof Error ? e.message : String(e)) + '。已停止后续操作，请在日志中核对当前账号。');
          }
          results = [...results, ...processed];
          batch.done = results.length;
          const completed = new Set(processed.map(result => result.mid));
          selected = selected.filter(id => !completed.has(id));
          if (!processed.length || response.headers.get('X-BiliGuard-Batch-Stopped') === '1') break;
        }
        if (results.length < ids.length) notice = '已处理 ' + results.length + ' 个账号，其余操作已停止。';
      } finally {
        batch = undefined;
        await Promise.all([load().catch(report), refreshDashboard().catch(report)]);
      }
    });
  }
  async function changeProtection(mid: string, kind: string, add: boolean) {
    await act(async () => {
      await api('protection', { mid: mid.trim(), kind, add, note: add ? note : '', owner:dash?.account.mid });
      if (add) note = '';
      if (!add && kind === 'unblock') selected = selected.filter(id => id !== mid);
      await load();
      await refreshDashboard();
    });
  }
  async function reviewCandidate(mid: string, kind: string) {
    await act(async () => {
      await api('candidates/review',{owner:dash?.account.mid,mid,kind});
      selected = selected.filter(id => id !== mid);
      await Promise.all([load(),refreshDashboard()]);
    });
  }
  async function importWhite() {
    await act(async () => {
      const added = await api<number>('protection/import',{owner:dash?.account.mid,input:importText,note});
      importText = ''; note = '';
      notice = '新增 ' + added + ' 个白名单账号。';
      await Promise.all([load(),refreshDashboard()]);
    });
  }
  async function importFile(file: File | undefined) {
    if (!file) return;
    if (file.size>32000) {error='名单文件超过 32 KB，请拆成多份导入。';return;}
    importText=await file.text();
  }
  async function importSelection() {
    const current=view;
    const owner=dash?.account.mid;
    let ids:string[]=[];
    await act(async()=>{
      ids=await api<string[]>('selection/'+current,{owner,input:importText});
      if(current===view && owner===dash?.account.mid){
        importText='';
        if(current!=='black')selected=ids;
        notice='从名单中匹配到 '+ids.length+' 个可操作账号。';
      }
    });
    if(ids.length && current==='black' && current===view && owner===dash?.account.mid) await applyRelation('block',ids);
  }
  async function bulkRetention(retain: boolean) {
    await act(async () => {
      await api('blacklist/retention',{owner:dash?.account.mid,mids:selected,retain});
      selected = [];
      await load();
    });
  }
  async function bulkScans(op: string) {
    if (op === 'clean' && !window.confirm('清理所有未完成扫描任务？已采集的评论会保留。')) return;
    await act(async () => {
      const count = await api<number>('scan/bulk/'+op,{});
      notice = '已更新 ' + count + ' 项任务。';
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
    page = Math.max(0,Math.min(totalPages-1,page + delta));
    pageEntry = page + 1;
    rows = [];
    void load().catch(report);
  }
  function setScanHistory(completed: boolean) {
    showCompletedScans = completed;
    page = 0;
    pageEntry = 1;
    rows = [];
    saveRouteState();
    void load().catch(report);
  }
  onMount(() => {
    const syncRoute = () => {
      const [path, query = ''] = location.hash.slice(1).split('?');
      const [next, id = ''] = path.split('/');
      if (next === 'debug') debugID = /^\d+$/.test(id) ? id : '';
      navigate(groups.some(group => group.items.some(item => item[0] === next)) ? next : 'home', next === 'detections' && /^\d+$/.test(id) ? id : '', false,new URLSearchParams(query));
    };
    syncRoute();
    window.addEventListener('hashchange',syncRoute);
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
    return () => { clearInterval(refresh); events.close(); polling = false; clearTimeout(pollTimer); window.removeEventListener('hashchange',syncRoute); };
  });
</script>

{#snippet pagination()}
  <form class="table-foot pagination" onsubmit={e=>{e.preventDefault();changePage((pageEntry||1)-1-page)}}>
    <button class="secondary" type="button" disabled={page === 0 || busy} onclick={() => changePage(-1)}>上一页</button>
    <span>第 {page + 1} / {totalPages} 页 · 共 {compact(total)} 条</span>
    <button class="secondary" type="button" disabled={page + 1 >= totalPages || busy} onclick={() => changePage(1)}>下一页</button>
    <input class="page-entry" aria-label="跳转页码" type="number" min="1" max={totalPages} bind:value={pageEntry} required>
    <button class="secondary" disabled={busy}>跳转</button>
  </form>
{/snippet}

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
      {#if dash?.scan_alert}<div class="notice bad" role="alert">B 站限制请求，扫描队列已暂停。{dash.scan_alert} <button class="link" onclick={()=>navigate('scans')}>查看任务</button></div>{/if}
      <div class="page-head"><div><h1>{heading}</h1><p>{descriptions[view]}</p></div>
        {#if view === 'home'}<button class="primary" onclick={() => navigate('videos')}>搜索视频</button>{/if}
      </div>
      {#if error}<div class="notice bad" role="alert">{error}</div>{/if}
      {#if notice}<div class="notice good" role="status">{notice}</div>{/if}
      {#if batch}<div class="panel toolbar" role="status"><span class="grow">已核验 {batch.done} / {batch.total} 个账号{batch.stopped ? ' · 正在结束当前操作' : ''}</span><button class="secondary" disabled={batch.stopped} onclick={()=>{if (batch) batch.stopped=true}}>停止后续操作</button></div>{/if}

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
          <input aria-label="视频搜索" placeholder="关键词、BV 号、短链或分享文案" bind:value={search}>
          <button class="primary" disabled={busy}>搜索</button>
          <button class="secondary" type="button" disabled={busy} onclick={() => {search = ''; void findVideos('');}}>热门</button>
        </form>
        <form class="toolbar panel" onsubmit={(e)=>{e.preventDefault();void findVideos('',1,uploaderSearch.trim())}}>
          <input aria-label="UP 主投稿搜索" placeholder="UP 主 UID 或个人主页链接" bind:value={uploaderSearch} required>
          <button class="secondary" disabled={busy}>查找 UP 主投稿</button>
          <button type="button" class="secondary" disabled={busy||!uploaderSearch.trim()} onclick={()=>findDynamics(uploaderSearch.trim())}>查找 UP 主动态</button>
        </form>
        <div class="panel table-panel">
          <div class="panel-top"><h2>{activeUploader ? (videoSource==='dynamic' ? 'UP 主动态' : 'UP 主投稿') : videoQuery ? '搜索结果' : '热门视频'}</h2><button class="primary" disabled={busy || !selected.length} onclick={enqueue}>加入队列（{selected.length}）</button></div>
          <div class="table-scroll"><table><thead><tr><th><label class="check"><input type="checkbox" checked={allPageSelected} indeterminate={somePageSelected && !allPageSelected} disabled={busy || !pageIDs.length} onchange={(e) => togglePageSelection(e.currentTarget.checked)}>全选</label></th><th>视频</th><th>UP 主</th><th>发布时间</th><th>参考评论数</th></tr></thead><tbody>
          {#each videos as v (v.aid)}
            <tr><td><input type="checkbox" aria-label={'选择 ' + v.title} disabled={busy} checked={selectedSet.has(v.aid)} onchange={() => select(v.aid)}></td><td><a href={videoURL(v.bvid)} target="_blank" rel="noreferrer">{v.title}</a><small>{v.bvid}{videoSource==='videos' ? ' · av'+v.aid : ''}{v.scanned ? ' · 已扫描，可重新入队' : ''}</small></td><td>{#if Number(v.mid)>0}<a href={profileURL(v.mid)} target="_blank" rel="noreferrer">{v.uploader || v.mid}</a>{:else}{v.uploader || '—'}{/if}</td><td>{date(v.published)}</td><td>{v.expected || '—'}</td></tr>
          {/each}</tbody></table></div>
          {#if !videos.length}<div class="empty">暂无视频结果。</div>{/if}
          <div class="table-foot pagination"><button class="secondary" disabled={busy || videoPage<=1} onclick={()=>videoSource==='dynamic' ? findDynamics(activeUploader,videoPage-1) : findVideos(videoQuery,videoPage-1,activeUploader)}>上一页</button><span>第 {videoPage}{videoSource==='videos'&&(videoQuery || activeUploader) ? ' / '+videoPages : ''} 页</span><button class="secondary" disabled={busy || (videoSource==='dynamic' ? !nextDynamic : videoPage>=videoPages)} onclick={()=>videoSource==='dynamic' ? findDynamics(activeUploader,videoPage+1) : findVideos(videoQuery,videoPage+1,activeUploader)}>下一页</button></div>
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
            <strong>B 站热门榜自动扫描</strong>
            <small>{dash?.ranking.message || '按榜单顺序使用空闲并发名额，上一批结束后再补下一批。'}</small>
            {#if dash?.ranking.enabled && dash.ranking.next}<small>下次最早刷新 {date(dash.ranking.next)}</small>{/if}
          </div>
          <label>榜单分区<select value={dash?.ranking.region ?? 0} disabled={busy||!dash} onchange={e=>{
            const region=Number(e.currentTarget.value);
            void act(async()=>{await api('scans/ranking',{enabled:dash?.ranking.enabled ?? false,region});await refreshDashboard()});
          }}>
            <option value={0}>全站</option><option value={1}>动画</option><option value={3}>音乐</option><option value={4}>游戏</option><option value={36}>知识</option><option value={160}>生活</option><option value={188}>科技</option><option value={119}>鬼畜</option>
          </select></label>
          <button class={dash?.ranking.enabled ? 'secondary' : 'primary'} disabled={busy || !dash} onclick={() => act(async () => {
            const enabled = !dash?.ranking.enabled;
            await api('scans/ranking', { enabled });
            await refreshDashboard();
            notice = enabled ? '已启用热门榜自动扫描。' : '已停止加入和启动榜单任务。正在运行的任务会继续。';
          })}>{dash?.ranking.enabled ? '关闭自动扫描' : '开启自动扫描'}</button>
        </div>
        <form class="panel toolbar" onsubmit={e=>{e.preventDefault();void saveTracking(trackMode)}}>
          <div class="grow"><strong>UP 主追扫</strong><small>{tracking?.message || (tracking?.mode ? '已开启追扫' : '定期检查最新投稿或图文动态')}</small></div>
          <input aria-label="追扫 UP 主" placeholder="UP 主 UID 或主页链接" bind:value={trackedUploader} required>
          <select aria-label="追扫范围" bind:value={trackMode}><option value="both">投稿和动态</option><option value="videos">仅投稿</option><option value="dynamic">仅动态</option></select>
          <button class="secondary" disabled={busy}>保存追扫</button>
          {#if tracking?.mode}<button type="button" class="secondary" disabled={busy} onclick={()=>saveTracking('')}>停止追扫</button>{/if}
        </form>
        <div class="panel table-panel">
          <div class="panel-top">
            <div class="panel-actions" role="group" aria-label="扫描任务状态">
              <button class={!showCompletedScans ? 'primary' : 'secondary'} aria-pressed={!showCompletedScans} onclick={() => setScanHistory(false)}>扫描队列</button>
              <button class={showCompletedScans ? 'primary' : 'secondary'} aria-pressed={showCompletedScans} onclick={() => setScanHistory(true)}>已完成</button>
            </div>
            {#if !showCompletedScans}<div class="panel-actions">
              <button class="secondary" disabled={busy} onclick={()=>bulkScans('pause')}>全部暂停</button>
              <button class="secondary" disabled={busy} onclick={()=>bulkScans('resume')}>全部继续</button>
              <button class="secondary" disabled={busy} onclick={()=>bulkScans('clean')}>清理队列</button>
            </div>{/if}
          </div>
          <div class="table-scroll"><table><thead><tr><th>视频</th><th>状态</th><th>一级 / 二级</th><th>已完成楼层</th><th>覆盖率估计</th><th>操作</th></tr></thead><tbody>
          {#each shownScans as r (r.id)}
            <tr><td>{r.title}<small>{r.bvid}{r.origin === 'ranking' ? ' · 热门榜' : ''}</small></td><td><span class="chip" class:safe={r.status === 'done'}>{statusLabel(r.status)}</span>{#if r.status === 'done'}<small>{date(r.updated)}</small>{/if}{#if r.error}<small>{r.error}</small>{/if}</td><td>{r.primary_count} / {r.secondary_count}</td><td>{r.threads_done} / {r.threads}</td><td>{coverage(r)}{#if Number(r.missing_replies) > 0}<small>二级回复少于参考数 {r.missing_replies} 条</small>{/if}</td><td>
              {#if r.status !== 'done'}<button class="secondary" disabled={busy} onclick={() => act(async () => { await api('scans/' + r.id + '/' + (r.status === 'queued' || r.status === 'running' ? 'pause' : 'resume'), {}); await refreshDashboard(); })}>{r.status === 'running' || r.status === 'queued' ? '暂停' : '继续'}</button>
              {:else}<button class="secondary" disabled={busy} onclick={()=>act(async()=>{await api('scans/'+r.id+'/rescan',{});setScanHistory(false);await refreshDashboard();notice='任务已重新入队。';})}>重新扫描</button>{/if}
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
            {@render pagination()}
          {/if}
          <div class="table-foot">覆盖率按实际取得的唯一评论数与 B 站参考总数估算。已到末页的楼层会保留实际取得的评论和计数差额。</div>
        </div>
      {:else if view === 'login'}
        <div class="panel login-panel">
          <h2>{dash?.account.logged ? dash.account.name : '扫码登录'}</h2>
          {#if dash?.account.logged}<p>UID {dash.account.mid}</p>{/if}
          {#if dash?.account.cookie_error}<p class="notice bad">{dash.account.cookie_error}</p>{/if}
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
          <div class="panel"><h2>数据库备份</h2><p>每 24 小时生成一份快照，保留最近 7 份自动备份。手动备份和升级前快照会继续保留。</p><button class="secondary" disabled={busy} onclick={() => act(async () => {await api('backup', {});backupFiles=await api<BackupFile[]>('backups'); notice = '备份已写入数据目录的 backups 文件夹。';})}>立即备份</button>
          {#each backupFiles as file (file.name)}
            <div class="queue-line"><span>{file.type} · {date(file.time)}<small>{mib(file.size)}</small></span><a class="link" href={'/api/backups/'+encodeURIComponent(file.name)} download>下载</a></div>
          {/each}
          <hr><button class="secondary" disabled={busy} onclick={() => {if (window.confirm('保存扫描断点并停止 BiliGuard 服务？')) void act(async()=>{await api('service/stop',{});notice='服务已停止。需要继续使用时，请重新启动 BiliGuard。';});}}>安全停止服务</button></div>
        </div>
      {:else}
        {#if view === 'follow'}<div class="panel toolbar">
          <div class="grow"><strong>{dash?.follow.complete ? '关注快照完整' : '关注快照 ' + statusLabel(dash?.follow.status)}</strong><small>已保存 {compact(dash?.follow.count)} 人 · 本次报告 {compact(dash?.follow.expected)} 人 · 最近完整同步 {date(dash?.follow.last)}{dash?.follow.error ? ' · ' + dash.follow.error : ''}</small></div><button class="primary" disabled={busy || (!dash?.account.logged && !dash?.account.expired)} onclick={() => sync('follow')}>立即同步</button>
        </div>{/if}
        {#if view === 'manual'}<form class="panel toolbar" onsubmit={(e) => {e.preventDefault(); void importWhite();}}>
          <textarea aria-label="账号 UID 或主页链接" placeholder="粘贴 UID、主页链接、CSV 或 JSON" rows="3" required bind:value={importText}></textarea><input aria-label="备注" placeholder="备注（可选）" bind:value={note}><button class="primary" disabled={busy || !dash?.account.logged}>导入白名单</button>
          <label>读取名单文件<input type="file" accept=".csv,.json,.txt" onchange={e=>importFile(e.currentTarget.files?.[0])}></label>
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
            <button class="secondary" disabled={busy || !selected.length || !dash?.account.logged} onclick={()=>bulkRetention(true)}>保留所选</button>
            <button class="secondary" disabled={busy || !selected.length || !dash?.account.logged} onclick={()=>bulkRetention(false)}>移出保留名单</button>
          {:else}<span class="grow">{dash?.follow.complete ? '关注快照有效' : '关注快照待核验，暂停拉黑'}</span>
            <label class="check"><input type="checkbox" bind:checked={reviewed} onchange={updateDetectionFilters}>查看已复核</label>
          {/if}
          <button class="secondary" disabled={busy || !dash?.account.logged || reviewed} onclick={selectAllAccounts}>全选筛选结果</button>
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
              <button class="secondary" disabled={busy || !dash?.account.logged || legacyDetections} onclick={selectAllAccounts}>全选筛选结果</button>
              <button class="secondary" disabled={busy || !selected.length} onclick={()=>{selected=[]}}>清空选择</button>
              <button class="danger" disabled={busy || !selected.length || !dash?.follow.complete} onclick={()=>applyRelation('block',selected)}>拉黑所选（{selected.length}）</button>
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
        <form class="panel toolbar" onsubmit={e=>{e.preventDefault();listKeyword=queryText.trim();updateDetectionFilters();}}>
          <input aria-label="搜索当前列表" placeholder={view === 'logs' && logKind === 'logs' ? '搜索操作或关键词' : '搜索 UID、用户名或关键词'} bind:value={queryText}>
          <button class="secondary" disabled={busy}>搜索</button>
          {#if view === 'black' || view === 'candidates' || view === 'detections'}
            <select aria-label="排序" bind:value={sortOrder} onchange={updateDetectionFilters}>
              <option value="">最近优先</option>
              <option value={view === 'black' ? 'oldest' : 'score'}>{view === 'black' ? '最早拉黑优先' : '规则分从高到低'}</option>
            </select>
          {/if}
          {#if ['black','candidates','manual','detections'].includes(view)}
            <a class="link" href={exportURL('csv')} download>导出 CSV</a><a class="link" href={exportURL('json')} download>导出 JSON</a><a class="link" href={exportURL('uid')} download>导出 UID</a>
          {/if}
        </form>
        {#if ['candidates','black','detections'].includes(view)}
          <details class="panel"><summary>批量导入账号</summary>
            <form class="form" onsubmit={e=>{e.preventDefault();void importSelection()}}>
              <small>{view==='black' ? '读取导入名单，确认后逐个核验并拉黑。' : '在当前本地记录中匹配 UID，加入批量复核选择。'}</small>
              <textarea aria-label="待导入名单" placeholder="粘贴 UID、主页链接、CSV 或 JSON" rows="3" required bind:value={importText}></textarea>
              <label>读取名单文件<input type="file" accept=".csv,.json,.txt" onchange={e=>importFile(e.currentTarget.files?.[0])}></label>
              <button class="secondary" disabled={busy || !dash?.account.logged || (view==='black'&&!dash?.follow.complete) || reviewed}>读取导入名单</button>
            </form>
          </details>
        {/if}
        {#if results.length}<div class="panel"><h2>本批操作结果</h2>{#each results as v}<div class="queue-line"><span>{v.mid} · {statusLabel(v.status)}</span><span>{v.detail}</span></div>{/each}</div>{/if}
        <div class="panel table-panel"><div class="table-scroll"><table>
          <thead><tr>
          {#if view === 'detections'}<th><label class="check"><input type="checkbox" checked={allPageSelected} indeterminate={somePageSelected && !allPageSelected} disabled={busy || !pageIDs.length} onchange={(e) => togglePageSelection(e.currentTarget.checked)}>全选本页</label></th><th>视频与评论</th><th>账号</th><th>分类</th><th>理由与证据</th><th>拉黑状态</th>
          {:else if view === 'logs'}<th>时间</th><th>操作</th><th>详情</th>{#if logKind === 'actions'}<th>处理</th>{/if}
          {:else}
            {#if selectableList}<th><label class="check"><input type="checkbox" checked={allPageSelected} indeterminate={somePageSelected && !allPageSelected} disabled={busy || !pageIDs.length} onchange={(e) => togglePageSelection(e.currentTarget.checked)}>全选本页</label></th>{/if}
            <th>账号</th><th>{view === 'candidates' ? '证据' : view === 'follow' ? '关注时间' : view === 'black' ? '时间与来源' : view === 'manual' ? '备注' : '保护来源'}</th><th>状态或操作</th>
          {/if}
          </tr></thead>
          <tbody>{#each rows as r}
          <tr>
          {#if view === 'detections'}
            <td><input type="checkbox" aria-label={'选择账号 ' + r.mid} disabled={busy || !canSelectAccount(r)} checked={selectedSet.has(String(r.mid)) && canSelectAccount(r)} onchange={() => select(String(r.mid))}></td>
            <td><a href={videoURL(r.bvid) + '?comment_on=' + r.rpid} target="_blank" rel="noreferrer">{r.bvid}</a><small>评论 {r.rpid} · {date(r.posted)}</small><div class="comment">{r.body}</div><button class="link" onclick={()=>{debugID=String(r.rpid);navigate('debug')}}>调试或用本机模型复核</button></td>
            <td><a href={profileURL(r.mid)} target="_blank" rel="noreferrer">{r.name || 'B 站主页'}</a><small>MID {r.mid}</small></td><td><span class="chip" class:hit={r.class === 'AI_CONFIRMED' || r.class === 'AI_LIKELY'}>{statusLabel(r.class)}</span></td>
            <td>{r.reason}<small>规则 {evidence(r.rules)}<br>关键词 {evidence(r.keywords)}<br>{date(r.detected)}</small><small>{r.stale?'旧判定 · 待复查':'规则版本 '+r.rule_version}{r.score!=null?' · 规则分 '+r.score:''}</small></td>
            <td><div class="detection-action">
              <span class="chip">{r.block_state === 'unknown' ? '未核验' : statusLabel(r.block_state)}</span>
              {#if r.protection}<small>{statusLabel(r.protection)}</small>
              {:else if !r.stale && r.block_state !== 'blocked'}
                <button class="secondary" disabled={busy || !dash?.account.logged || !dash.follow.complete} onclick={() => applyRelation('block',[String(r.mid)])}>拉黑账号</button>
              {/if}
            </div></td>
          {:else if view === 'logs'}
            <td>{date(r.time)}</td><td>{statusLabel(r.action)}{#if r.mid}<small>{r.name ? r.name+' · ' : ''}UID {r.mid} · {statusLabel(r.status)}</small>{/if}</td><td>{r.detail}</td>
            {#if logKind === 'actions'}<td>{#if ['unknown','failed','pending'].includes(String(r.status))}<button class="secondary" disabled={busy} onclick={() => applyRelation(r.action === 'block' ? 'block' : 'unblock',[String(r.mid)])}>核验或重试</button>{/if}</td>{/if}
          {:else}
            {#if selectableList}<td><input type="checkbox" aria-label={'选择账号 ' + r.mid} disabled={busy || !canSelectAccount(r)} checked={selectedSet.has(String(r.mid)) && canSelectAccount(r)} onchange={() => select(String(r.mid))}></td>{/if}
            <td><div class="user">{#if r.face}<img class="avatar" src={String(r.face)} alt="" loading="lazy">{/if}<div><a href={profileURL(r.mid)} target="_blank" rel="noreferrer">{r.name || 'B 站主页'}</a><small>UID {r.mid}</small>
            {#if view === 'candidates'}
              {#if r.signature}<small>{r.signature}</small>{/if}
              {#if r.level != null || r.verify != null || r.vip != null}<small>{[r.level != null ? '等级 ' + r.level : '', r.verify != null ? ([0,1].includes(Number(r.verify)) ? '已认证' : '未认证') : '', r.vip != null ? (Number(r.vip)>0 ? '大会员' : '普通会员') : ''].filter(Boolean).join(' · ')}</small>{/if}
            {/if}</div></div></td>
            {#if view === 'candidates'}
              <td><button class="link" onclick={() => navigate('detections',String(r.mid))}>{r.hits} 条评论 · {r.videos} 个视频</button>{#if r.score != null}<small>规则分 {r.score}</small>{/if}
                {#if r.review_rpid}<button class="link" onclick={()=>{debugID=String(r.review_rpid);navigate('debug')}}>本机模型复核</button>{/if}
              </td>
              <td><span class="chip">{r.review === 'false_positive' ? '已标误报' : r.review === 'ignore' ? '已忽略' : '待处理'}</span>
                <div class="panel-actions">
                {#if r.review}
                  <button class="link" disabled={busy || !dash?.account.logged} onclick={()=>reviewCandidate(String(r.mid),'restore')}>恢复待处理</button>
                {:else if canSelectAccount(r)}
                  <button class="link" disabled={busy || !dash?.account.logged || !dash.follow.complete} onclick={() => applyRelation('block',[String(r.mid)])}>拉黑</button>
                  <button class="link" disabled={busy || !dash?.account.logged} onclick={()=>reviewCandidate(String(r.mid),'false_positive')}>标为误报</button>
                  <button class="link" disabled={busy || !dash?.account.logged} onclick={()=>reviewCandidate(String(r.mid),'ignore')}>忽略</button>
                  <button class="link" disabled={busy || !dash?.account.logged} onclick={()=>changeProtection(String(r.mid),'manual',true)}>加入白名单</button>
                {/if}</div>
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
        {@render pagination()}</div>
      {/if}
    </section>
  </main>
</div>
