<script lang="ts">
  import {onMount} from 'svelte';
  type History = { video: string; text: string; posted?: number };
  type Sample = { text: string; nickname?: string; signature?: string; mid?: string; video?: string; history?: History[]; level?:number; verify?:number; vip?:number; is_reply?:boolean; avatar_blue?:number };
  type Result = { input: Sample; protection:string;eligible:boolean; evidence: { class: string; normalized: string; reason: string; keywords: string[];version:number;offline:{score:number;raw:number;signals:{label:string;group:string;weight:number;hit?:string;pattern?:string}[]} } };
  type ModelResult = { verdict: 'ai'|'human'|'unknown'; reason: string };
  type Label = 'ai'|'human'|'unknown';
  let { call,initialID='' }: { call: <T>(url: string, data?: unknown) => Promise<T>;initialID?:string } = $props();

  const classes: Record<string,string> = { AI_CONFIRMED:'明确 AI 证据', AI_LIKELY:'疑似 AI', HUMAN_ORIGINAL:'未发现足够线索', UNCERTAIN:'待判定', WEAK_MATCH:'仅弱特征', NO_EVIDENCE:'无有效证据' };
  const labels = { ai:'确认为 AI', human:'确认为真人', unknown:'无法判断' };
  let mode = $state<'single'|'batch'>('single');
  let format = $state('jsonl');
  let sample = $state<Sample>({ text:'', nickname:'', signature:'', mid:'', video:'' });
  let data = $state('');
  let results = $state<Result[]>([]);
  let annotations = $state<Record<number,string>>({});
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');
  let model = $state('');
  let provider = $state('ollama');
  let address = $state('http://127.0.0.1:11434');
  let models = $state<string[]>([]);
  let modelLoading = $state(false);
  let modelResult = $state<ModelResult>();
  let storedID=$state('');

  async function handle(work: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = '';
    notice = '';
    try { await work(); }
    catch (e) { error = e instanceof Error ? e.message : String(e); }
    finally { busy = false; }
  }
  async function check() {
    await handle(async () => {
      annotations = {};
      results = [];
      results = await call<Result[]>('detections/debug', mode === 'single' ? {sample} : {format, data});
      notice = '完成 ' + results.length + ' 条规则测试。';
    });
  }
  async function loadStored(id:string){
    await handle(async()=>{
      sample=await call<Sample>('detections/comment/'+encodeURIComponent(id.trim()));
      mode='single';
      results=await call<Result[]>('detections/debug',{sample});
    });
  }
  onMount(()=>{
    try {
      const saved=JSON.parse(localStorage.getItem('biliguard-local-model') ?? '{}');
      provider=saved.provider==='openai'?'openai':'ollama';
      if (typeof saved.address==='string') address=saved.address;
      if (typeof saved.model==='string') model=saved.model;
    } catch { /* local browser storage is optional */ }
    void refreshModels(false);
    if(initialID){storedID=initialID;void loadStored(initialID);}
  });
  async function loadFile(file: File | undefined) {
    if (!file) return;
    await handle(async () => {
      if (file.size > 110000) throw new Error('请选择小于 110 KB 的样本文件。');
      format = file.name.toLowerCase().endsWith('.csv') ? 'csv' : 'jsonl';
      data = await file.text();
    });
  }
  async function mark(result: Result, index: number, label: Label) {
    await handle(async () => {
      await call('detections/annotations', { sample: result.input, label });
      annotations = { ...annotations, [index]: labels[label] };
      notice = '标注已存入本地样本库。';
    });
  }
  async function runModel() {
    await handle(async () => {
      modelResult = undefined;
      modelResult = await call<ModelResult>('detections/model-check',{model,text:sample.text,provider,address});
      saveModel();
    });
  }
  function saveModel(){
    try{localStorage.setItem('biliguard-local-model',JSON.stringify({provider,address,model}))}catch{/* optional storage */}
  }
  async function refreshModels(showError=true){
    modelLoading=true;
    try{
      models=await call<string[]>('detections/models',{provider,address});
      if(!models.includes(model)) model=models[0]??'';
      saveModel();
    }catch(e){if(showError)error=e instanceof Error?e.message:String(e)}
    finally{modelLoading=false}
  }
</script>

{#if error}<div class="notice bad" role="alert">{error}</div>{/if}
{#if notice}<div class="notice good" role="status">{notice}</div>{/if}

<div class="panel toolbar">
  <div class="grow panel-actions">
    <button class={mode === 'single' ? 'primary' : 'secondary'} onclick={() => mode='single'}>单条测试</button>
    <button class={mode === 'batch' ? 'primary' : 'secondary'} onclick={() => mode='batch'}>批量测试</button>
  </div>
  <a class="secondary" href="/api/detections/annotations" download>导出人工标注 JSONL</a>
</div>
<div class="panel toolbar"><label>本地评论 ID <input inputmode="numeric" bind:value={storedID} placeholder="可从检测结果跳转"></label><button class="secondary" disabled={busy||!storedID.trim()} onclick={()=>loadStored(storedID)}>加载并调试</button></div>

<div class="split">
  <form class="panel form" onsubmit={(e) => {e.preventDefault(); void check();}}>
    {#if mode === 'single'}
      <label>评论正文<textarea rows="5" required maxlength="4096" bind:value={sample.text}></textarea></label>
      <div class="debug-options">
        <label>账号 MID<input inputmode="numeric" pattern="[0-9]*" bind:value={sample.mid} placeholder="可选，从本地库载入历史"></label>
        <label>视频 BV 或 AV 号<input bind:value={sample.video} placeholder="可选，用于读取同视频评论及其他视频记录"></label>
      </div>
      <details><summary>提供账号资料</summary>
        <div class="form debug-details">
          <label>昵称<input bind:value={sample.nickname}></label>
          <label>签名<input bind:value={sample.signature}></label>
          <label>账号等级<input type="number" min="0" max="6" bind:value={sample.level}></label>
          <label class="check"><input type="checkbox" bind:checked={sample.is_reply}>这条评论是楼中楼回复</label>
        </div>
      </details>
    {:else}
      <label>格式<select bind:value={format}><option value="jsonl">JSONL</option><option value="csv">CSV</option></select></label>
      <label>选择样本文件<input type="file" accept=".jsonl,.csv,text/csv" onchange={(e) => loadFile(e.currentTarget.files?.[0])}></label>
      <label>样本数据<textarea rows="8" required bind:value={data} placeholder={format === 'jsonl' ? '{"text":"评论正文","mid":"可选的数字 MID"}' : 'text,mid,nickname,signature,video'}></textarea></label>
      <small>每批最多 100 条。必填字段为 text，可附 mid、nickname、signature、video、posted 和 history。</small>
    {/if}
    <button class="primary" disabled={busy}>{busy ? '处理中…' : '运行本地规则'}</button>
  </form>

  <div class="panel form">
    <h2>可选 AI 接入</h2>
    <p>可在本机 Ollama 或兼容 OpenAI 的本机服务中选择模型。每次复核只提交当前这一条评论。</p>
    <label>模型接口<select bind:value={provider} onchange={()=>{models=[];model='';void refreshModels(false)}}><option value="ollama">Ollama</option><option value="openai">OpenAI 兼容接口</option></select></label>
    <label>本机地址<input bind:value={address} placeholder="http://127.0.0.1:11434"></label>
    <button class="secondary" disabled={modelLoading} onclick={()=>refreshModels()}>刷新模型列表</button>
    {#if models.length}<label>模型<select bind:value={model} onchange={saveModel}>{#each models as name}<option value={name}>{name}</option>{/each}</select></label>
    {:else}<label>模型名称<input bind:value={model} placeholder="已安装的模型名称"></label>{/if}
    <button class="secondary" disabled={busy || mode !== 'single' || !sample.text.trim() || !model.trim()} onclick={runModel}>用本机模型复核</button>
    {#if modelResult}<div class="notice good"><strong>{labels[modelResult.verdict]}</strong><div>{modelResult.reason}</div></div>{/if}
  </div>
</div>

{#each results as result, index}
  <details class="panel debug-result" open={results.length === 1 || index === 0}>
    <summary><strong>评论 {index + 1}</strong><span class="chip" class:hit={['AI_CONFIRMED','AI_LIKELY'].includes(result.evidence.class)}>{classes[result.evidence.class]}</span></summary>
    <div class="debug-details">
      <div class="debug-options">
        <div><h2>原始评论</h2><pre>{result.input.text}</pre></div>
        <div><h2>归一化</h2><pre>{result.evidence.normalized}</pre></div>
      </div>
      <p>{result.evidence.reason}</p>
      <small>规则版本 {result.evidence.version} · {result.protection || '无本地已知保护'} · {result.eligible?'满足候选证据条件':'未达到候选条件'}</small>
      {#if result.evidence.keywords.length}<small>命中内容　{result.evidence.keywords.join('、')}</small>{/if}
      <details open>
        <summary>Cleaner 账号分 {result.evidence.offline.score} · 同页原始分 {result.evidence.offline.raw}</summary>
        {#each result.evidence.offline.signals as score}
          <div class="queue-line">
            <div>{score.label}{score.hit?' · '+score.hit:''}{#if score.pattern}<small><code>{score.pattern}</code></small>{/if}</div>
            <strong>{score.weight>0?'+':''}{score.weight}</strong>
          </div>
        {/each}
      </details>
      <div class="panel-actions" role="group" aria-label="人工标注">
        {#each ['ai','human','unknown'] as label}
          <button class="secondary" disabled={busy} onclick={() => mark(result,index,label as Label)}>{labels[label as Label]}</button>
        {/each}
        {#if annotations[index]}<span class="chip safe">{annotations[index]}</span>{/if}
      </div>
    </div>
  </details>
{/each}

