// Calls only the pinned upstream recognition functions. No browser or network.
const fs = require('node:fs');
const cleaner = require('./cleaner-offline.cjs');
const fixtures = fs.readFileSync('tests/fixtures/ai_comments.jsonl', 'utf8').trim().split(/\r?\n/).map(JSON.parse);
const extra = [
  { id:'P01', text:'回复 @对方 ：今天真热', is_reply:true },
  { id:'P02', text:'回复　 @🐋🐋 : \n @太郎 我来看看', is_reply:true },
  { id:'P03', text:'回复 @'+'🐋'.repeat(21)+'：正文' },
  { id:'P04', text:'邮箱 foo+tag@site.com' },
  { id:'P05', text:'自定义词 [x].* 和 肥魚', words:['[x].*','肥鱼'] },
  { id:'P06', nickname:'a.b[账号]', text:'无正文特征', names:['a.b[账号]'] },
  { id:'P07', text:'鱼竿：想做一支' },
  { id:'P08', text:'台灣鯨魚觀察' },
  { id:'P09', text:'日本鱼塘来了，數量x1234，时间12:300，x15' },
  { id:'P10', text:'本鱼塘很有名。本鱼看完了。' },
  { id:'P11', text:'@小林 主人，先说：从字幕到配音，应该看两遍。', nickname:'小林家的鲸鲸', level:2, verify:0, vip:1, video:'v1', history:[{video:'v1',text:'给主人汇报：记一笔运镜的变化。'}] },
  { id:'P12', text:'其他回复', level:6, verify:1, vip:1, is_up:true },
  { id:'P13', text:'😀😀😀😀😀😀' },
  { id:'P14', text:'捕捉x99999与 x12，时间 12:1234 再看 1:04。' },
  { id:'P15', text:'纯文本测试\n## 看完了\n   1. 记一笔', nickname:'鲸鲸' },
  { id:'P16', text:'任务完成', nickname:'本鱼', context:{top_count:3, prior_pages:2, called_out:3} },
  { id:'P17', text:'普通回复', avatar_blue:0.4, level:4 },
  { id:'P18', text:'普通回复', avatar_blue:0.25, level:4 }
];
const output = [...fixtures,...extra].map((s) => {
  const texts=[s,...((s.history||[]).filter(h=>s.video&&h.video===s.video))].map(h=>({text:h.text,isReply:!!h.is_reply}));
  const c=s.context||{};
  const result=cleaner.judge({uname:s.nickname||'',sign:s.signature||'',level:s.level,verify:s.verify,vip:s.vip,avatarBlue:s.avatar_blue,mid:'123'},texts,
    {topCount:c.top_count??texts.filter(t=>!t.isReply).length, upMid:s.is_up?'123':undefined, priorPages:c.prior_pages, calledOut:c.called_out});
  return { sample:s, score:result.score, raw:result.raw, level:cleaner.levelOf(result.score,60) };
});
fs.writeFileSync('tests/fixtures/upstream_parity.json', JSON.stringify(output,null,2)+'\n');

