// MIT, ybyz2/bilibili-dafeiyu-blocker e19566e384eef5996ad0dccf66e0c706520832eb
  var Pure = (function () {

    /* ---------- 常量 ---------- */

    /* 写接口的节奏。B站会限流（-509），这些数字偏保守：
       宁可慢一点，也别把账号搞进风控。 */
    var TIMING = {
      delGap: 350,        /* 两条删除之间的间隔 */
      blockGap: 260,      /* 两批拉黑之间的间隔 */
      retryMax: 3,        /* 单个目标的最多重试次数 */
      delStartDelay: 500, /* 点确认后先等这么久再发第一条，给「刚点完就切页」留出拦截窗口 */
      reqTimeout: 15000,  /* 单个写请求的超时 */
      retryBase: 1200     /* -509 退避基数：1.2s / 2.4s / 3.6s */
    };

    /* 批量拉黑接口一次能塞多少人 */
    var BLOCK_BATCH = 50;

    var LIMITS = {
      words: 1000,        /* 自定义屏蔽词个数上限 */
      names: 1000,        /* 自定义屏蔽用户名个数上限 */
      wordLen: 24,        /* 单个条目字数上限（词与用户名共用） */
      countTrack: 50000,  /* 计数去重表上限 */
      errs: 20            /* 任务失败明细最多留几条 */
    };

    /*
     * 池子能装多少条「页面已加载出来的评论」。
     *
     * 这是删除 / 拉黑候选集的唯一来源，所以它直接决定了
     * 「滚很久之后回头还能处理多少」。
     * 2 万条 ≈ 9.8MB 堆内存（实测），换来的是长评论区不用来回滚。
     */
    var POOL_CAP = 20000;

    /*
     * 本地账本上限。拉黑表和删除表分开算 —— 原来共用一个 BOOK_CAP：
     *   - 拉黑表 m：每条 {mid, {n 名字, t 时间}}，占 ~48 字节，用户真正会回头查，留 3000 条
     *   - 删除表 r：每条 {rpid: 时间}，占 ~30 字节，纯粹用来「别再删一遍」，不需要名字
     * 共用 3000 本来就跟池子对不上：池子里能装 2 万条、账本只记得 3000 条，
     * 中间那批删完刷新就被忘了，会重新进候选再删一遍。
     */
    var BOOK_MID_CAP = 3000;    /* 拉黑表：3000 条 ≈ 140KB */
    var BOOK_DEL_CAP = 20000;   /* 删除表：2 万条 ≈ 605KB，和 POOL_CAP 对齐 */

    var VALID_TIER = { cup: 1, standard: 1, kill: 1, atonly: 1 };
    var VALID_SUB  = { only: 1, whole: 1, none: 1 };

    var DEFAULT_CONFIG = {
      tier: 'standard', sub: 'only', showCount: true, showActs: false, words: [], names: []
    };

    function hasOwn(o, k) { return Object.prototype.hasOwnProperty.call(o, k); }

    /* ---------- 简繁：不做文本转换，把字扩成字符类 ---------- */

    /*
     * 思路：不做文本转换，而是把判定用的每个字都扩成「简繁体字符类」。
     *   /鱼/  变成  /[鱼魚]/
     * 这样一条正则同时吃简体和繁体，不用在每条评论上跑一遍转换。
     *
     * 表只收「判定词里真用得到」的字。目前全部判定词
     *   肥鱼 / 鲸 / 大肥鱼 / 鲸鱼 / 大肥鲸 / 鲸鱼娘 / 本鲸 / 本鱼 / 本肥鱼 / 主人 / 鱼
     * 拆开去重也只有 8 个不同字（主人大娘本肥鱼鲸），
     * 其中真有繁体写法的只有两个：鱼->魚、鲸->鯨。
     * 其余六个字简繁同形，放进去也是白占地方。
     *
     * 编码：<简><繁> 连续拼接；同一个简体有多个繁体时用 ~ 接在后面。
     * 以后新增含繁体字的判定词时，在这里补一对就行。
     * 自定义屏蔽词也走这张表：表里没收的字，自定义词就只按原字匹配。
     * 想让自定义词也全面繁简通吃，得把完整繁简表换回来。
     */
    var S2T_RAW = '鱼魚鲸鯨';

    /* '鱼魚鲸鯨' -> { 鱼: '魚', 鲸: '鯨' } */
    function parseS2T(raw) {
      var d = Object.create(null), i = 0, n = raw.length, k, v;
      while (i < n) {
        k = raw.charAt(i++);
        v = raw.charAt(i++);
        while (i < n && raw.charAt(i) === '~') {
          v += raw.charAt(i + 1);
          i += 2;
        }
        if (k && v) d[k] = v;
      }
      return d;
    }

    var S2T = parseS2T(S2T_RAW);

    /* 正则元字符转义表。等价于 /[.*+?^$ {}()|[\]\\\/-]/g，写成转义形式免得
       编辑器 / 打包器把 $ 后面的花括号当成模板占位符 */
    var RE_ESC = /[.*+?^$\x7b\x7d()|[\x5d\\\/-]/g;  /* eslint-disable-line no-useless-escape */

    /* 把正则元字符转义，供拼装用。必须在展开之前作用于原始词。 */
    function escapeRe(s) {
      return s.replace(RE_ESC, '\\$&');
    }

    /* '大肥鱼' -> '大肥[鱼魚]'；没有繁体变体的字原样保留 */
    function expandWord(w, table) {
      var out = '', i, ch, t;
      for (i = 0; i < w.length; i++) {
        ch = w.charAt(i);
        t = (table || S2T)[ch];
        out += t ? '[' + ch + t + ']' : ch;
      }
      return out;
    }

    /*
     * 把一组词合成一个正则。
     * 先对每个原始词做元字符转义，再做繁体展开 —— 顺序不能反，
     * 否则展开出来的 [ ] 会被当成元字符转义掉。
     */
    function buildWordsRe(list, table) {
      var parts = [], i, re;
      for (i = 0; i < list.length; i++) {
        if (list[i]) parts.push(expandWord(escapeRe(list[i]), table));
      }
      if (!parts.length) return null;
      try { re = new RegExp(parts.join('|'), 'i'); } catch (e) { re = null; }
      if (!re) {
        /* 展开后破坏了正则结构，退回不展开的版本，至少还能按原词命中 */
        parts = [];
        for (i = 0; i < list.length; i++) {
          if (list[i]) parts.push(escapeRe(list[i]));
        }
        try { re = new RegExp(parts.join('|'), 'i'); } catch (e2) { re = null; }
      }
      return re;
    }

    /* ---------- 判定用到的正则 ---------- */

    /*
     * 账号名判定：只认「肥鱼」。
     * 这条比正文判定优先级高（命中就不再看档位），所以宁可窄。
     * 「小鲸」「鲸鱼娘」这种名字不认，靠正文品牌词兜底。
     */
    var RE_NAME  = buildWordsRe(['肥鱼']);
    var RE_BRAND = buildWordsRe(['大肥鱼', '肥鱼', '鲸鱼', '大肥鲸', '鲸鱼娘', '本鲸', '本鱼', '本肥鱼', '主人']);
    var RE_CHAR  = buildWordsRe(['鱼', '鲸']);   /* 杀戮档：单字 */

    /* 「回复 @xxx :」——B站自动拼的引用前缀，判 @ 之前要剥掉 */
    var RE_QUOTE = /^回复\s*@[\s\S]{0,40}?\s*[:：]\s*/;

    /*
     * 杀戮档的「全角标点 / 破折号 / 直角引号」合并成一条字符类。
     * 原来拆成三个正则逐条 test，没命中的评论要多扫两遍；
     * 合成一次扫描，判定结果和原来完全一致。
     */
    var RE_KILLP = /[：；「」]|[\u2014\u2015\u2500]|--/;

    /*
     * 有没有真的 @ 到人。
     * 原来只判 indexOf('@') !== -1，连「QQ 邮箱」「@所有人」这种正文里的
     * 裸 @ 也算命中 —— 标准档下就是一条误删。
     */
    var RE_AT = /(?:^|[^\w.+-])@[\w\u4e00-\u9fa5\u3040-\u30ff\uac00-\ud7af-]/;

    /* ---------- 判定内核 ---------- */

    function textOf(r) {
      var c = r && r.content;
      return c && typeof c.message === 'string' ? c.message : '';
    }

    /* 剥掉「回复 @xxx :」前缀。@ 只看剥完的正文，关键词看完整原文 */
    function stripQuotePrefix(full) {
      if (full.charCodeAt(0) === 0x56DE /* 回 */ && full.charCodeAt(1) === 0x590D /* 复 */) {
        var q = RE_QUOTE.exec(full);
        if (q) return full.slice(q[0].length);
      }
      return full;
    }

    /*
     * 先走 indexOf 的快速路径：绝大多数评论压根没有 @，
     * 没必要为它们跑一遍正则（这是每条评论都要过的热路径）。
     */
    function hasAt(body) {
      return body.indexOf('@') !== -1 && RE_AT.test(body);
    }

    /*
     * 唯一的判定入口。ctx 传三样东西：
     *   tier       当前档位
     *   custom     自定义屏蔽词正则（null = 没有词 / 构建失败）
     *   customName 自定义屏蔽用户名正则（同上）
     *
     * 优先级从上到下，命中即返回：
     *   0 自定义用户名 / 账号名含「肥鱼」（只看名字，不参与档位取舍）
     *   1 自定义屏蔽词（所有档位）      2 只屏蔽 @ 档到此为止
     *   3 品牌词                        4 小杯档到此为止
     *   5 @ 到人                        6 标准档到此为止
     *   7 单字鱼 / 鲸                   8 全角标点 / 破折号 / 直角引号
     */
    function isBlocked(r, ctx) {
      var full = textOf(r);
      var body = stripQuotePrefix(full);
      var m;

      /* 账号名判定：自定义用户名 + 内置「肥鱼」。只看名字，不参与档位取舍 */
      m = r && r.member;
      var uname = (m && (m.uname || m.name)) || '';
      if (uname) {
        if (ctx.customName && ctx.customName.test(uname)) return true;
        if (RE_NAME.test(uname)) return true;
      }

      /* 自定义屏蔽词：所有档位都生效 */
      if (ctx.custom && ctx.custom.test(full)) return true;

      if (ctx.tier === 'atonly') return hasAt(body);

      if (RE_BRAND.test(full)) return true;
      if (ctx.tier === 'cup') return false;
      if (hasAt(body)) return true;
      if (ctx.tier === 'standard') return false;
      if (RE_CHAR.test(full)) return true;
      return RE_KILLP.test(full);
    }

    /* ---------- 接口 URL 分类 ---------- */

    /*
     * url 在真实页面里不一定是字符串：xhr.open('GET', new URL(...)) 很常见，
     * Request 对象也会被直接传进 fetch。这里必须先归一化再判断，
     * 否则 indexOf 会抛 TypeError —— 而它是在页面调用 open/send 的栈里抛的，
     * 等于我们把人家的请求打断了。
     */
    function normalizeUrl(url) {
      if (url && typeof url !== 'string') {
        /* Request 有 .url，URL 有 .href，两者都得认。
           原来只认 .href，fetch(new Request(...)) 会被 String() 成
           "[object Object]"，于是首屏判断失灵、评论也过滤不掉。 */
        if (typeof url.url === 'string' && url.url) return url.url;
        if (typeof url.href === 'string') return url.href;
        return String(url);
      }
      return url || '';
    }

    /*
     * 认四种评论接口，返回 0 / 1 / 2：
     *   1 = 一级评论（main / wbi/main / 老式 reply?）
     *   2 = 楼中楼（reply/reply）
     *   0 = 不管是（del / add / action / report 一律放行）
     */
    function apiKind(url) {
      url = normalizeUrl(url);
      if (!url || url.indexOf('/x/v2/reply') === -1) return 0;
      if (url.indexOf('/x/v2/reply/reply') !== -1) return 2;
      if (url.indexOf('/x/v2/reply/wbi/main') !== -1) return 1;
      if (url.indexOf('/x/v2/reply/main') !== -1) return 1;
      if (url.indexOf('/x/v2/reply?') !== -1) return 1;
      return 0;
    }

    /*
     * 首屏请求判定：换了排序、换了视频、刷新，都会重新拉第一页。
     * wbi/main 用 pagination_str={"offset":""}，旧版用 next=0 / pn=1。
     *
     * kind 收进函数内部判断。原来靠调用方写 kind === 1 短路，
     * 语义上很危险：以后多加一处调用漏写，展开楼中楼时就会清空整个池子。
     */
    function isFirstPageReq(url, kind) {
      if (kind !== undefined && kind !== 1) return false;
      if (!url) return false;
      var u = url;
      try { u = decodeURIComponent(url); } catch (e) {}
      if (u.indexOf('pagination_str') !== -1) return u.indexOf('"offset":""') !== -1;
      if (!/[?&]next=/.test(u) && !/[?&]pn=/.test(u)) return true;
      return /[?&]next=0(&|$)/.test(u) || /[?&]pn=1(&|$)/.test(u);
    }

    /* ---------- 错误码 ---------- */

    /*
     * 错误码翻译成人话。宁可说清楚，也别把 -509 这种数字直接丢给用户。
     *   -101 未登录  -111 csrf 失效  -352 / -509 风控限流
     *   -403 没权限  22008 黑名单满  22120 已在黑名单  12022 已经删了
     * 返回 null = 算成功。
     */
    function explain(code, message) {
      if (code === 0) return null;
      if (code === -101) return '未登录，请先登录 B 站';
      if (code === -111) return '登录状态失效了（csrf 校验失败），刷新页面再试';
      if (code === -352) return '触发风控了，等几分钟再试';
      if (code === -509) return '请求过于频繁，已自动放慢';
      if (code === 22001) return '不能对自己操作';
      if (code === 22008) return '黑名单满了，得先清理';
      if (code === 22120) return null;      /* 已经在黑名单里，算成功 */
      if (code === 12022) return null;      /* 评论已经没了，算成功 */
      if (code === 12002) return '评论区已关闭';
      if (code === 12009) return '评论区类型不对，这个位置的评论删不了';
      if (code === 12006) return '这条评论不存在了';
      if (code === -403) return '没有权限：删除只能管理自己稿件下的评论区';
      if (code === -404) return '目标不存在（可能已被删除）';
      if (code === -999) return '网络错误';
      return message || ('失败（错误码 ' + code + '）');
    }

    /*
     * 哪些错误码要继续跑下去。登录态 / 权限 / 风控这类问题，
     * 后面每一条都会以同样的理由失败，继续只会白烧风控额度。
     */
    function isFatal(code) {
      return code === -101 || code === -111 || code === -403 || code === -352;
    }

    /*
     * 只有 -509（请求过快）重试有意义。
     * -352 是风控黑名单级别，几乎不可能在一次任务里恢复：
     * 重试间隔 1.2s/2.4s/3.6s 单条要耗 7 秒，100 条就是十几分钟，
     * 期间用户只看到进度条不动。所以 -352 不重试，直接让任务停下。
     */
    function shouldRetry(code, attempt) {
      return code === -509 && attempt < TIMING.retryMax;
    }

    /* ---------- 数据整形 ---------- */

    /* ['a', null, 1, '  ok  ', 'OK', ''] -> ['ok']，去空、去重、截断 */
    function cleanWords(raw, cap) {
      var out = [], seen = Object.create(null), i, w, lw;
      if (!Array.isArray(raw)) return out;
      if (!cap) cap = LIMITS.words;
      for (i = 0; i < raw.length && out.length < cap; i++) {
        w = raw[i];
        if (typeof w !== 'string') continue;
        w = w.replace(/^\s+|\s+$/g, '').slice(0, LIMITS.wordLen);
        if (!w) continue;
        lw = w.toLowerCase();
        if (seen[lw]) continue;
        seen[lw] = 1;
        out.push(w);
      }
      return out;
    }

    /*
     * 配置白名单。
     * 必须用 hasOwnProperty 查白名单。普通对象字面量继承 Object.prototype，
     * VALID_TIER['constructor'] 是真值 —— 配置里 tier 写成 'constructor' 会通过校验，
     * 而 isBlocked 里所有档位分支都落空，用户会莫名其妙发现「屏蔽强度自己变严了」。
     */
    function normalizeConfig(o) {
      var cfg = { tier: DEFAULT_CONFIG.tier, sub: DEFAULT_CONFIG.sub,
                  showCount: DEFAULT_CONFIG.showCount, showActs: DEFAULT_CONFIG.showActs,
                  words: [], names: [] };
      if (!o || typeof o !== 'object') return cfg;
      if (typeof o.tier === 'string' && hasOwn(VALID_TIER, o.tier)) cfg.tier = o.tier;
      if (typeof o.sub === 'string' && hasOwn(VALID_SUB, o.sub)) cfg.sub = o.sub;
      if (typeof o.showCount === 'boolean') cfg.showCount = o.showCount;
      if (typeof o.showActs === 'boolean') cfg.showActs = o.showActs;
      if (Array.isArray(o.words) && o.words.length) cfg.words = cleanWords(o.words, LIMITS.words);
      if (Array.isArray(o.names) && o.names.length) cfg.names = cleanWords(o.names, LIMITS.names);
      return cfg;
    }

    /* 新增条目只做「能不能加」的判断，不改任何状态。cap / unit 让词和用户名共用一套规则 */
    function validateWord(raw, existing, cap, unit) {
      var w = (raw == null ? '' : String(raw)).replace(/^\s+|\s+$/g, '').replace(/\s+/g, ' ');
      if (!w) return { ok: false, msg: (unit || '词') + '不能为空' };
      if (w.length > LIMITS.wordLen) return { ok: false, msg: '最多 ' + LIMITS.wordLen + ' 个字' };
      if (existing.length >= (cap || LIMITS.words)) {
        return { ok: false, msg: '最多 ' + (cap || LIMITS.words) + ' 个' + (unit || '词') };
      }
      for (var i = 0; i < existing.length; i++) {
        if (existing[i].toLowerCase() === w.toLowerCase()) return { ok: false, msg: '这个已经有了' };
      }
      return { ok: true, word: w };
    }

    /*
     * 账本清洗。账本可能被旧版本 / 手改 / 写到一半被打断搞脏，
     * 出现 {m:{111:null}} 这种值。读取方直接读 .t / .n，
     * 一个 null 就能抛 TypeError —— 而瘦身在落盘路径上，
     * 抛出去会把拉黑任务的收尾一起带崩。
     */
    function normalizeBook(raw) {
      var b = (raw && typeof raw === 'object') ? raw : {};
      if (!b.m || typeof b.m !== 'object') b.m = {};
      if (!b.r || typeof b.r !== 'object') b.r = {};
      var k, v;
      for (k in b.m) {
        v = b.m[k];
        if (!v || typeof v !== 'object') b.m[k] = { n: '', t: 0 };
        else if (typeof v.t !== 'number') v.t = 0;
      }
      for (k in b.r) {
        if (typeof b.r[k] !== 'number') b.r[k] = 0;
      }
      return b;
    }

    /* 取条目时间，脏数据（null / 非对象）一律当 0，别让排序抛异常 */
    function midTime(it) {
      return (it && typeof it === 'object' && it.t) || 0;
    }

    /* 账本瘦身。两个表各自按自己的上限裁，返回被删掉的键数。 */
    function pruneBookObject(b, midCap, delCap) {
      var keys = [], k, i, dropped = 0;
      for (k in b.m) keys.push(k);
      if (keys.length > midCap) {
        keys.sort(function (x, y) { return midTime(b.m[x]) - midTime(b.m[y]); });
        for (i = 0; i < keys.length - midCap; i++) { delete b.m[keys[i]]; dropped++; }
      }
      var rk = [];
      for (k in b.r) rk.push(k);
      if (rk.length > delCap) {
        rk.sort(function (x, y) { return (b.r[x] || 0) - (b.r[y] || 0); });
        for (i = 0; i < rk.length - delCap; i++) { delete b.r[rk[i]]; dropped++; }
      }
      return dropped;
    }

    /* 账本条目 -> 展示用的数组，按时间倒序 */
    function bookToArray(b) {
      var arr = [], k, it;
      for (k in b.m) {
        it = b.m[k];
        arr.push({
          mid: k,
          name: (it && typeof it === 'object' && it.n) || '',
          t: (it && typeof it === 'object' && it.t) || 0
        });
      }
      arr.sort(function (x, y) { return y.t - x.t; });
      return arr;
    }

    /* 评论对象 -> 池子里的紧凑条目。字段全部字符串化，省内存也省得后面反复判空。 */
    function makePoolItem(r) {
      return {
        rpid: '' + r.rpid,
        oid: (r.oid != null ? '' + r.oid : ''),
        type: (r.type != null ? '' + r.type : ''),
        mid: (r.mid != null ? '' + r.mid : (r.member && r.member.mid != null ? '' + r.member.mid : '')),
        name: (r.member && (r.member.uname || r.member.name)) || '',
        text: textOf(r),  /* 留原文：切换档位 / 改屏蔽词时要对已加载的评论重新判定 */
        hit: false,       /* 命中档位规则 */
        pinned: false     /* 置顶评论，写操作一律跳过 */
      };
    }

    /*
     * rpid 的合法性。被删 / 折叠的评论常见 rpid=0 或缺失。
     * 早期只判 !r.rpid，0 会被当成有效值放行，
     * 结果所有 rpid=0 的评论共用一个 poolSeen['0'] 槽位，互相覆盖。
     */
    function validRpid(rpid) {
      if (rpid == null) return '';
      var s = '' + rpid;
      if (!s || s === '0' || s === 'undefined' || s === 'null') return '';
      return s;
    }

    /* 页面类型：决定拉黑按钮放哪儿更有用 */
    function pageKind(loc) {
      var h = loc.hostname, p = loc.pathname;
      if (h === 'space.bilibili.com') return 'space';
      if (h === 't.bilibili.com' || p.indexOf('/opus/') === 0 || p.indexOf('/dynamic/') === 0) return 'dynamic';
      if (p.indexOf('/video/') === 0 || p.indexOf('/bangumi/') === 0 || p.indexOf('/list/') === 0) return 'video';
      return 'other';
    }

    /* 去重的 mid 列表（拉黑任务按它分批） */
    function uniqueMids(list) {
      var out = [], seen = Object.create(null), k, m;
      for (k = 0; k < list.length; k++) {
        m = list[k] && list[k].mid;
        if (!m || seen[m]) continue;
        seen[m] = 1;
        out.push(m);
      }
      return out;
    }

    return {
      TIMING: TIMING,
      LIMITS: LIMITS,
      BLOCK_BATCH: BLOCK_BATCH,
      POOL_CAP: POOL_CAP,
      BOOK_MID_CAP: BOOK_MID_CAP,
      BOOK_DEL_CAP: BOOK_DEL_CAP,
      DEFAULT_CONFIG: DEFAULT_CONFIG,
      S2T: S2T,
      hasOwn: hasOwn,
      parseS2T: parseS2T,
      escapeRe: escapeRe,
      expandWord: expandWord,
      buildWordsRe: buildWordsRe,
      textOf: textOf,
      hasAt: hasAt,
      isBlocked: isBlocked,
      normalizeUrl: normalizeUrl,
      apiKind: apiKind,
      isFirstPageReq: isFirstPageReq,
      explain: explain,
      isFatal: isFatal,
      shouldRetry: shouldRetry,
      cleanWords: cleanWords,
      normalizeConfig: normalizeConfig,
      validateWord: validateWord,
      normalizeBook: normalizeBook,
      midTime: midTime,
      pruneBookObject: pruneBookObject,
      bookToArray: bookToArray,
      makePoolItem: makePoolItem,
      validRpid: validRpid,
      pageKind: pageKind,
      uniqueMids: uniqueMids
    };
  })();


module.exports=Pure;
