<script lang="ts">
 import {onMount} from 'svelte';
 type Rule = {id:string;label:string;pattern:string;weight:number};
 type CustomRule = {name:string;pattern:string;kind:string;weight:number};
 type RuleConfig = {threshold:number;disabled:string[];custom:CustomRule[];avatar:boolean;fingerprints:boolean};
 type Engine = {version:number;source:string;commit:string;threshold:number;rules:Rule[];config:RuleConfig};
 type Recheck = {run:{id:number;version:number;total:number;changed:number;status:string};changes:{rpid:string;mid:string;previous:string;class:string;score:number|null;reason:string}[];offset:number;added:number;removed:number};
 let {call}: {call:<T>(url:string,data?:unknown)=>Promise<T>}=$props();
 const classes:Record<string,string>={AI_CONFIRMED:'明确证据',AI_LIKELY:'高度疑似',WEAK_MATCH:'弱特征',NO_EVIDENCE:'无有效证据',UNCERTAIN:'待判定',HUMAN_ORIGINAL:'旧版无充分证据'};
 let engine=$state<Engine>();
 let config=$state<RuleConfig>();
 let video=$state('');
 let mid=$state('');
 let filter=$state('');
 let recheck=$state<Recheck|null>();
 let error=$state('');
 let notice=$state('');
 let busy=$state(false);
 async function use(work:()=>Promise<void>){
  if(busy)return;
  busy=true;error='';notice='';
  try{await work()}catch(e){error=e instanceof Error?e.message:String(e)}finally{busy=false}
 }
 onMount(()=>{
  void use(async()=>{
   engine=await call<Engine>('detections/engine');
   config=engine.config;
   recheck=await call<Recheck|null>('detections/recheck');
  });
  const progress=setInterval(()=>{
   if(!busy&&recheck?.run.status==='running')void use(async()=>{recheck=await call<Recheck|null>('detections/recheck')});
  },1500);
  return()=>clearInterval(progress);
 });
</script>

{#if error}<div class="notice bad" role="alert">{error}</div>{/if}
{#if notice}<div class="notice good" role="status">{notice}</div>{/if}

{#if engine && config}
 <section class="panel form">
  <h2>dafeiyu-cleaner 离线规则 <span class="chip">版本 {engine.version}</span></h2>
  <small>当前阈值 {engine.threshold} 分。调整规则后，可通过下方历史复查更新旧判定。</small>
  <label>候选阈值<input type="number" min="25" max="99" bind:value={config.threshold}></label>
  <label class="check"><input type="checkbox" bind:checked={config.avatar}>后台采集头像蓝色特征</label>
  <label class="check"><input type="checkbox" bind:checked={config.fingerprints}>使用跨视频重复评论作为辅助证据</label>
  <a href={engine.source} target="_blank" rel="noreferrer">查看原版规则源码 · {engine.commit.slice(0,7)}</a>
  <details>
   <summary>启用或停用原版规则</summary>
   <div class="engine-rule-list">
    {#each engine.rules as rule (rule.id)}
     <div class="queue-line">
      <label><input type="checkbox" checked={!config.disabled.includes(rule.id)} onchange={e=>{
        if(config)config.disabled=e.currentTarget.checked ? config.disabled.filter(id=>id!==rule.id) : [...config.disabled,rule.id];
      }}> {rule.label}<small>{rule.pattern}</small></label>
      <span class="chip">{rule.weight>0?'+':''}{rule.weight}</span>
     </div>
    {/each}
   </div>
  </details>
  <details>
   <summary>自定义关键词和正则</summary>
   {#each config.custom as rule,index}
    <div class="debug-options">
     <label>规则名称<input maxlength="100" bind:value={rule.name}></label>
     <label>匹配方式<select bind:value={rule.kind}><option value="keyword">关键词</option><option value="regex">Go 正则</option></select></label>
     <label>匹配内容<input maxlength="400" bind:value={rule.pattern}></label>
     <label>分值<input type="number" min="-25" max="25" bind:value={rule.weight}></label>
     <button class="link" onclick={()=>{if(config) config.custom=config.custom.filter((_,i)=>i!==index)}}>删除</button>
    </div>
   {/each}
   <button class="secondary" disabled={config.custom.length>=20} onclick={()=>{config?.custom.push({name:'',pattern:'',kind:'keyword',weight:8})}}>添加自定义规则</button>
  </details>
  <div class="panel-actions">
   <button class="primary" disabled={busy} onclick={()=>use(async()=>{
    engine=await call<Engine>('detections/engine',config);config=engine.config;
    recheck=await call<Recheck|null>('detections/recheck');
    notice='规则已保存。规则有变化时，自动拉黑会关闭。';
   })}>保存检测规则</button>
  </div>
 </section>
{/if}
<section class="panel form">
 <h2>历史评论重新检测</h2>
 <small>切换规则前的记录可在检测结果中查看。生成预览并应用后，历史评论会按 Cleaner 重新筛选。</small>
 <div class="debug-options">
  <label>视频 BV 或 AV 号<input placeholder="留空代表全部视频" bind:value={video}></label>
  <label>账号 MID<input inputmode="numeric" placeholder="留空代表全部账号" bind:value={mid}></label>
  <label>旧判定范围<select bind:value={filter}><option value="">全部判定</option><option value="missed">未命中或弱特征</option><option value="uncertain">待判定</option></select></label>
 </div>
 <div class="panel-actions">
  <button class="primary" disabled={busy||recheck?.run.status==='running'} onclick={()=>use(async()=>{
   recheck=await call<Recheck>('detections/recheck',{video:video.trim(),mid:mid.trim(),filter});
  })}>生成本地复查预览</button>
  {#if recheck?.run.status==='running'}<small>后台正在复查，可以离开此页面。</small>{/if}
  {#if recheck?.run.status==='failed'}<small role="alert">复查失败，请重新生成预览。详情见程序日志。</small>{/if}
  {#if recheck?.run.status==='ready'}<button class="secondary" disabled={busy} onclick={()=>use(async()=>{
   if(recheck)recheck=await call<Recheck>('detections/recheck/'+recheck.run.id+'/apply',{});
   notice='已更新本地判定及候选名单。';
  })}>应用到本地判定</button>{/if}
 </div>
 {#if recheck}
  <small>规则版本 {recheck.run.version} · 已检查 {recheck.run.total} 条 · {recheck.run.changed} 条分类变化{recheck.run.status==='applied'?' · 已应用':''}</small>
  {#if recheck.run.status==='ready'||recheck.run.status==='applied'}
   <small>新增候选证据 {recheck.added} 条 · 移除候选证据 {recheck.removed} 条</small>
   {#if recheck.run.changed>50}
    <div class="panel-actions">
     <button class="secondary" disabled={busy||recheck.offset===0} onclick={()=>use(async()=>{recheck=await call<Recheck>('detections/recheck?offset='+Math.max(0,(recheck?.offset??0)-50));})}>上一页</button>
     <button class="secondary" disabled={busy||recheck.offset+50>=recheck.run.changed} onclick={()=>use(async()=>{recheck=await call<Recheck>('detections/recheck?offset='+((recheck?.offset??0)+50));})}>下一页</button>
    </div>
   {/if}
  {/if}
  <div class="engine-rule-list">{#each recheck.changes as row (row.rpid)}
   <div class="queue-line"><div>评论 {row.rpid} · {classes[row.previous]??'无旧判定'} → {classes[row.class]??row.class}<small>{row.reason}</small></div></div>
  {/each}</div>
 {/if}
</section>

