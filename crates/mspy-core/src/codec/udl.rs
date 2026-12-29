use super::*;

pub(crate) const MAGIC: u32 = 0x8188aa55;
pub(crate) const MAX: usize = 20_000;
const START: usize = 0x2400;
pub(crate) const SYLLABLES: [&str; 413] = [
    "a", "ai", "an", "ang", "ao", "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi",
    "bian", "biao", "bie", "bin", "bing", "bo", "bu", "ca", "cai", "can", "cang", "cao", "ce",
    "cen", "ceng", "cha", "chai", "chan", "chang", "chao", "che", "chen", "cheng", "chi", "chong",
    "chou", "chu", "chua", "chuai", "chuan", "chuang", "chui", "chun", "chuo", "ci", "cong", "cou",
    "cu", "cuan", "cui", "cun", "cuo", "da", "dai", "dan", "dang", "dao", "de", "dei", "den",
    "deng", "di", "dia", "dian", "diao", "die", "ding", "diu", "dong", "dou", "du", "duan", "dui",
    "dun", "duo", "e", "ei", "en", "eng", "er", "fa", "fan", "fang", "fei", "fen", "feng", "fiao",
    "fo", "fou", "fu", "ga", "gai", "gan", "gang", "gao", "ge", "gei", "gen", "geng", "gong",
    "gou", "gu", "gua", "guai", "guan", "guang", "gui", "gun", "guo", "ha", "hai", "han", "hang",
    "hao", "he", "hei", "hen", "heng", "hong", "hou", "hu", "hua", "huai", "huan", "huang", "hui",
    "hun", "huo", "ji", "jia", "jian", "jiang", "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju",
    "juan", "jue", "jun", "ka", "kai", "kan", "kang", "kao", "ke", "kei", "ken", "keng", "kong",
    "kou", "ku", "kua", "kuai", "kuan", "kuang", "kui", "kun", "kuo", "la", "lai", "lan", "lang",
    "lao", "le", "lei", "leng", "li", "lia", "lian", "liang", "liao", "lie", "lin", "ling", "liu",
    "lo", "long", "lou", "lu", "luan", "lue", "lun", "luo", "lv", "ma", "mai", "man", "mang",
    "mao", "me", "mei", "men", "meng", "mi", "mian", "miao", "mie", "min", "ming", "miu", "mo",
    "mou", "mu", "na", "nai", "nan", "nang", "nao", "ne", "nei", "nen", "neng", "ni", "nian",
    "niang", "niao", "nie", "nin", "ning", "niu", "nong", "nou", "nu", "nuan", "nue", "nun", "nuo",
    "nv", "o", "ou", "pa", "pai", "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao",
    "pie", "pin", "ping", "po", "pou", "pu", "qi", "qia", "qian", "qiang", "qiao", "qie", "qin",
    "qing", "qiong", "qiu", "qu", "quan", "que", "qun", "ran", "rang", "rao", "re", "ren", "reng",
    "ri", "rong", "rou", "ru", "rua", "ruan", "rui", "run", "ruo", "sa", "sai", "san", "sang",
    "sao", "se", "sen", "seng", "sha", "shai", "shan", "shang", "shao", "she", "shei", "shen",
    "sheng", "shi", "shou", "shu", "shua", "shuai", "shuan", "shuang", "shui", "shun", "shuo",
    "si", "song", "sou", "su", "suan", "sui", "sun", "suo", "ta", "tai", "tan", "tang", "tao",
    "te", "tei", "teng", "ti", "tian", "tiao", "tie", "ting", "tong", "tou", "tu", "tuan", "tui",
    "tun", "tuo", "wa", "wai", "wan", "wang", "wei", "wen", "weng", "wo", "wu", "xi", "xia",
    "xian", "xiang", "xiao", "xie", "xin", "xing", "xiong", "xiu", "xu", "xuan", "xue", "xun",
    "ya", "yan", "yang", "yao", "ye", "yi", "yin", "ying", "yo", "yong", "you", "yu", "yuan",
    "yue", "yun", "za", "zai", "zan", "zang", "zao", "ze", "zei", "zen", "zeng", "zha", "zhai",
    "zhan", "zhang", "zhao", "zhe", "zhei", "zhen", "zheng", "zhi", "zhong", "zhou", "zhu", "zhua",
    "zhuai", "zhuan", "zhuang", "zhui", "zhun", "zhuo", "zi", "zong", "zou", "zu", "zuan", "zui",
    "zun", "zuo",
];

pub(crate) fn syllable_id(s: &str) -> Result<u16> {
    SYLLABLES
        .binary_search(&s)
        .map(|n| n as u16)
        .map_err(|_| invalid("音节不在微软拼音表中"))
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct Key {
    pub text: String,
    pub ids: Vec<u16>,
}
impl Key {
    pub fn from_word(word: &Word) -> Result<Self> {
        if !(2..=12).contains(&word.syllables.len()) || word.text.chars().count()!=word.syllables.len() ||
        !word.text.chars().all(|c| matches!(c,'\u{3400}'..='\u{4dbf}'|'\u{4e00}'..='\u{9fff}'|'\u{f900}'..='\u{faff}')){
            return Err(invalid("词条须包含 2–12 个基本多文种平面汉字，且一字一音"))
        }
        Ok(Self {
            text: word.text.clone(),
            ids: word
                .syllables
                .iter()
                .map(|s| syllable_id(s))
                .collect::<Result<_>>()?,
        })
    }
    pub fn word(&self) -> Result<Word> {
        Ok(Word {
            text: self.text.clone(),
            syllables: self
                .ids
                .iter()
                .map(|id| syllable(*id).map(String::from))
                .collect::<Result<_>>()?,
            weight: None,
        })
    }
    fn index(&self) -> Result<([u8; 4], usize)> {
        let mut initials = [0; 4];
        let mut acc = 0usize;
        for (i, (dst, id)) in initials.iter_mut().take(3).zip(&self.ids).enumerate() {
            *dst = match syllable(*id)?.as_bytes().first().copied().ok_or_else(bad)? {
                b'f' | b'w' => b'h',
                b'n' | b'r' => b'l',
                c @ b'a'..=b'z' => c,
                _ => return Err(bad()),
            };
            if i < 2 {
                acc = acc * 27 + usize::from(*dst - b'a' + 1)
            }
        }
        Ok((initials, acc.checked_sub(1).ok_or_else(bad)?))
    }
}
fn syllable(id: u16) -> Result<&'static str> {
    SYLLABLES.get(usize::from(id)).copied().ok_or_else(bad)
}
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub raw: [u8; 60],
    pub key: Key,
    pub bucket: usize,
    pub active: bool,
}
impl Row {
    pub fn new(key: Key, time: u32) -> Result<Self> {
        let mut raw = [0; 60];
        let (initials, bucket) = key.index()?;
        set(&mut raw, 0, time)?;
        put(&mut raw, 4, &initials)?;
        put(&mut raw, 8, &[1, 0, key.ids.len() as u8, 0x5a])?;
        for (i, v) in key
            .text
            .encode_utf16()
            .chain(key.ids.iter().copied())
            .enumerate()
        {
            put(&mut raw, 12 + 2 * i, &v.to_le_bytes())?;
        }
        Ok(Self {
            raw,
            key,
            bucket,
            active: true,
        })
    }
    fn parse(raw: [u8; 60]) -> Result<Self> {
        let len = usize::from(byte(&raw, 10)?);
        check((2..=12).contains(&len))?;
        let text = utf16(part(&raw, 12, len * 2)?, false)?;
        check(!text.contains('\0') && text.chars().count() == len)?;
        let mut ids = Vec::with_capacity(len);
        for i in 0..len {
            let id = u16_at(&raw, 12 + 2 * (len + i))?;
            syllable(id)?;
            ids.push(id);
        }
        let key = Key { text, ids };
        let (initials, bucket) = key.index()?;
        check(part(&raw, 4, 4)? == initials)?;
        Ok(Self {
            raw,
            key,
            bucket,
            active: byte(&raw, 11)? == 0x5a,
        })
    }
}
#[derive(Default)]
pub(crate) struct Table {
    pub rows: Vec<Row>,
    pub reason: Option<String>,
    original: Vec<u8>,
}
fn disk_len(n: usize, m: usize) -> Result<usize> {
    check(n <= MAX && m <= 2048)?;
    let len = total(START, n + m, 60, true)?;
    check(len <= 0x145380)?;
    Ok(len)
}
pub(crate) fn decode(b: &[u8]) -> Result<Table> {
    check(u32_at(b, 0)? == MAGIC && u32_at(b, 4)? == FORMAT && u32_at(b, 8)? == COMPLETE)?;
    let n = u32_at(b, 12)? as usize;
    let m = u32_at(b, 16)? as usize;
    check(disk_len(n, m)? == b.len())?;
    let mut histogram = [0u32; 728];
    let mut rows = Vec::with_capacity(n);
    let mut last = 0;
    for i in 0..n {
        let r = Row::parse(array(b, START + i * 60)?)?;
        check(last <= r.bucket)?;
        last = r.bucket;
        *histogram.get_mut(last).ok_or_else(bad)? += 1;
        rows.push(r);
    }
    for (i, count) in histogram.iter().enumerate() {
        check(u32_at(b, 1024 + 4 * i)? == *count)?;
    }
    let reason = if m != 0 {
        Some("包含未知的次级词条，已限制为只读".into())
    } else if part(b, 1024 + 4 * 728, 4 * (2048 - 728))?
        .iter()
        .any(|x| *x != 0)
    {
        Some("包含未识别的索引数据，已限制为只读".into())
    } else {
        None
    };
    Ok(Table {
        rows,
        reason,
        original: b.to_vec(),
    })
}
impl Table {
    pub fn encode(&self, time: Option<u32>) -> Result<Bytes> {
        if let Some(reason) = &self.reason {
            return Err(unsupported(reason));
        }
        let n = self.rows.len();
        if n > MAX {
            return Err(invalid("超过 20,000 条上限（含已删除词条），无法安全写入"));
        }
        let len = disk_len(n, 0)?;
        let mut out = vec![0; len];
        if self.original.is_empty() {
            set(&mut out, 0, MAGIC)?;
            set(&mut out, 4, FORMAT)?;
            set(&mut out, 8, COMPLETE)?;
        } else {
            put(&mut out, 0, part(&self.original, 0, 1024)?)?;
            if u32_at(&self.original, 12)? as usize == n {
                let start = START + 60 * n;
                put(&mut out, start, part(&self.original, start, len - start)?)?;
            }
        }
        set(&mut out, 12, n as u32)?;
        if let Some(time) = time {
            set(&mut out, 20, time)?;
        }
        let mut last = 0;
        for (i, r) in self.rows.iter().enumerate() {
            check(last <= r.bucket && r.bucket < 728)?;
            last = r.bucket;
            let pos = 1024 + 4 * last;
            let count = u32_at(&out, pos)?;
            set(&mut out, pos, count + 1)?;
            put(&mut out, START + 60 * i, &r.raw)?;
        }
        Ok(out.into())
    }
}
