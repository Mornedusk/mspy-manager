use crate::{
    codec::udl::{Key, syllable_id},
    *,
};
use pinyin::{ToPinyin, ToPinyinMulti};
use std::{collections::HashMap, sync::LazyLock};

static COMMON: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    "重庆市 chong qing shi
重庆 chong qing
银行 yin hang
音乐 yin yue
成长 cheng zhang
重要 zhong yao
处理 chu li
行走 xing zou
会计 kuai ji
便宜 pian yi
参差 cen ci
朝阳 zhao yang
重复 chong fu
单纯 dan chun
调度 diao du
佛像 fo xiang
给予 ji yu
降落 jiang luo
倔强 jue jiang
楷模 kai mo
角色 jue se
积累 ji lei
尽管 jin guan
矩形 ju xing
可汗 ke han
露出 lu chu
模样 mu yang
宁愿 ning yuan
强大 qiang da
悄悄 qiao qiao
盛开 sheng kai
省悟 xing wu
似的 shi de
宿舍 su she
调整 tiao zheng
慰藉 wei jie
血泊 xue po
应届 ying jie
载重 zai zhong
占领 zhan ling
挣扎 zheng zha
只好 zhi hao
中间 zhong jian
重点 zhong dian
转载 zhuan zai
卓越 zhuo yue
行长 hang zhang
银行行长 yin hang hang zhang
行业 hang ye
行列 hang lie
行动 xing dong
行人 xing ren
实行 shi xing
行驶 xing shi
行为 xing wei
执行 zhi xing
旅行 lv xing
长大 zhang da
长安 chang an
长江 chang jiang
长沙 chang sha
长城 chang cheng
长久 chang jiu
长度 chang du
校长 xiao zhang
家长 jia zhang
重新 chong xin
重量 zhong liang
重启 chong qi
重建 chong jian
重叠 chong die
重阳 chong yang
认真 ren zhen
快乐 kuai le
乐器 yue qi
乐队 yue dui
乐章 yue zhang
乐谱 yue pu
娱乐 yu le
了解 liao jie
了解了 liao jie le
了不起 liao bu qi
得了 de le
觉得 jue de
睡觉 shui jiao
醒来 xing lai
觉悟 jue wu
调查 diao cha
调节 tiao jie
调试 tiao shi
调研 diao yan
弹琴 tan qin
子弹 zi dan
弹性 tan xing
便捷 bian jie
方便 fang bian
传记 zhuan ji
传播 chuan bo
传说 chuan shuo
参加 can jia
人参 ren shen
参观 can guan
差距 cha ju
出差 chu chai
差别 cha bie
选择 xuan ze
着急 zhao ji
着火 zhao huo
着手 zhuo shou
着重 zhuo zhong
看着 kan zhe
衣着 yi zhuo
还款 huan kuan
归还 gui huan
还是 hai shi
还有 hai you
朝代 chao dai
朝鲜 chao xian
朝气 zhao qi
朝向 chao xiang
地方 di fang
地图 di tu
大地 da di
目的 mu di
薄荷 bo he
柏林 bo lin
厦门 xia men
大厦 da sha
曾经 ceng jing
结束 jie shu
结实 jie shi
解放 jie fang
单元 dan yuan
单于 chan yu
测试 ce shi
中国 zhong guo
微软 wei ruan
拼音 pin yin
输入 shu ru
词库 ci ku
词典 ci dian
你好 ni hao
世界 shi jie
用户 yong hu
学习 xue xi
自己 zi ji
女儿 nv er
绿茶 lv cha
略微 lue wei
虐待 nue dai"
        .lines()
        .filter_map(|s| s.split_once(' '))
        .collect()
});

pub(crate) fn normalize(s: &str) -> Result<String> {
    let s = s.trim().to_lowercase().replace('ü', "v");
    let s = match s.as_str() {
        "lve" => "lue",
        "nve" => "nue",
        "jve" => "jue",
        "qve" => "que",
        "xve" => "xue",
        "yve" => "yue",
        "jv" => "ju",
        "qv" => "qu",
        "xv" => "xu",
        "yv" => "yu",
        _ => &s,
    };
    syllable_id(s)?;
    Ok(s.to_owned())
}

pub(crate) fn annotate(
    text: &str,
    code: Option<&str>,
    weight: Option<u32>,
) -> Result<(Word, bool)> {
    let n = text.chars().take(13).count();
    if !(2..=12).contains(&n) {
        return Err(invalid("词条需为 2–12 个汉字"));
    }
    let mut syllables = Vec::with_capacity(n);
    let mut ambiguous = false;
    if let Some(s) = code.filter(|s| !s.trim().is_empty()) {
        for item in s.split_whitespace() {
            if syllables.len() == n || item.len() > 16 {
                return Err(invalid("拼音长度不符"));
            }
            syllables.push(normalize(item)?);
        }
    } else {
        let mut remaining = text;
        while !remaining.is_empty() {
            let found = remaining
                .char_indices()
                .map(|(i, _)| i)
                .chain([remaining.len()])
                .rev()
                .find_map(|i| COMMON.get(remaining.get(..i)?).map(|s| (i, *s)));
            if let Some((size, readings)) = found {
                for s in readings.split_ascii_whitespace() {
                    syllables.push(normalize(s)?);
                }
                remaining = remaining.get(size..).ok_or_else(codec::bad)?;
                continue;
            }
            let ch = remaining.chars().next().ok_or_else(codec::bad)?;
            let primary = normalize(ch.to_pinyin().ok_or_else(|| invalid("缺少读音"))?.plain())?;
            if let Some(multi) = ch.to_pinyin_multi() {
                ambiguous |= multi
                    .into_iter()
                    .any(|p| normalize(p.plain()).is_ok_and(|x| x != primary));
            }
            syllables.push(primary);
            remaining = remaining.get(ch.len_utf8()..).ok_or_else(codec::bad)?;
        }
    }
    let word = Word {
        text: text.into(),
        syllables,
        weight,
    };
    Key::from_word(&word)?;
    Ok((word, ambiguous))
}
