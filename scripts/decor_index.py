"""Offline reference index. Does not fetch, activate or redistribute models."""
import argparse
import csv
import json
import re
import unicodedata
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# Name cues take precedence over broad legacy tags. Category is the fallback.
# A role suggests composition; it does not authorize automatic placement.
TAXONOMY = r"""
鱼缸与水景|客厅、阅读角、接待区|承重柜或沿墙落地，留正面观赏位|aquari\w*|fish ?tank|koi pond|fish ?bowl|鱼缸|水族|水槽景|水景|水族館
壁炉与炉边|客厅、会客厅、旅馆|实墙居中，留炉前空间|fire ?place|mantel\w*|hearth|log holder|firewood|壁炉|壁爐|柴堆|暖炉
乐器与琴架|客厅、音乐角、舞台|落地琴或挂琴，留演奏面|piano|violin|cello|guitar|lute|banjo|ukulele|trumpet|saxophone|drum(?:s|set)?|flute|harp|琴|吉他|鼓|乐器
唱片与音响|客厅、咖啡馆、书房|矮柜放唱机，邻格收唱片|gramophone|phonograph|stereo|turntable|vinyl|record player|jukebox|disc rack|speaker|radio|唱片|音箱|收音机|留声机|唱机|音响
玩偶与布偶|卧室、起居室、儿童角|床头柜、稳定搁板，面向活动区|plush\w*|stuffed (?:toy|animal)|teddy\w*|dolls?|puppet|玩偶|娃娃|毛绒|布偶
球类与运动|儿童角、运动区、活动室|球托、器械架，避开通道|(?:base|foot|soccer|basket|volley|tennis|beach|pool|patch|rugby) ?balls?|balls?|skateboard|racket|篮球|足球|球拍|皮球|滑板
积木与微缩模型|起居室、儿童角、收藏架|低矮玩具柜或有边托盘|toy(?:s| \w+)?|figurine\w*|miniature\w*|model (?:train|car|plane|ship)|building blocks|lego|积木|玩具|小火车|模型车
棋盘与桌游|休闲区、书房、活动室|棋盘居中，留操作面|chess\w*|mahjong|poker|tarot|checkers|board game|dice|playing cards|棋|麻将|桌游|扑克牌
相机与旅行纪念|书房、卧室、玄关|书桌小件或玄关收纳位|camera|photo album|postcard\w*|souvenir|suitcase|luggage|backpack|相机|相册|明信片|行李|旅行|背包
地图与科学仪器|书房、研究所、教室|书柜、桌角或专用展台|globe|microscope|telescope|map(?:s)?|planetarium|binoculars|compass|地球仪|显微镜|望远镜|地图|星图
针线与手作|卧室、手工角、工作室|工作台一端或手作篮|sewing|knit\w*|yarn|spool\w*|thread|crochet|针线|毛线|纺织|缝纫|线轴
画材与创作|书房、画室、教室|画架靠采光侧，笔刷聚成一组|easel|paint ?brush\w*|palette|canvas|paint cans?|画架|画板|调色盘|画笔|画布
书刊与阅读|书房、卧室、客厅|叠书配立书，柜格错层|book(?:s|case|shelf|shelves|stand)?|magazine\w*|newspaper|storybook|书籍|书本|书架|叠书|書櫃|书柜|书签|杂志|报纸
文具与信件|书房、前台、玄关|桌边或墙上，留写字区|inkwell|pencil\w*|quill|letter\w*|mail(?:box)?|notebook|stationery|scroll|pin ?board|文具|信件|笔|印章|信箱|便笺|手账
茶咖与杯壶|餐厅、客厅、咖啡馆|托盘、餐边柜、挂杯架|tea(?:pot|cup|set| kettle| tray| set| cups?)|coffee (?:maker|cup|machine|pot|grinder)|espresso|mugs?|cups?|kettle|water jug|tea|咖啡机|茶具|茶壶|茶杯|茶盘|茶饮|水壶|杯
糕点与烘焙|厨房、餐厅、面包店|砧板、甜点架或餐盘|pastr\w*|bread\w*|toast|cookies?|dough\w*|cakes?|muffins?|pie|rolling pin|baking|蛋糕|饼干|面包|吐司|面团|擀面杖|甜点
水果与食材|厨房、餐厅、摊位|果盘、蔬菜筐、食材架|fruits?|banana\w*|apples?|grapes?|orange fruit|vegetable\w*|carrots?|pumpkins?|berries|watermelon|potatoes|tomato\w*|蔬|水果|果盘|苹果|南瓜|食材
菜品与饮品|厨房、餐厅、店铺|餐盘、吧台或备餐位|dapizza|lemonade|olives|croissant|pizza|burger\w*|sushi|rice|sandwich|steak|soup|milk|juice|salad|noodles|drinks?|beer|wine|cocktail|soda|米饭|沙拉|牛奶|饮料|料理|饭团|寿司
餐具与桌面布置|餐厅、厨房、茶室|成套餐具配托盘，留就餐位|tableware|cutlery|chopsticks?|plates?|bowl\w*|fork|napkin\w*|trays?|place setting|餐具|碗|筷|餐巾|盘碟|餐盘
调味品与瓶罐|厨房、茶室、商铺|灶侧层板或浅托盘|spices?|salt|pepper|condiment\w*|jars?|bottles? of oil|oil bottle|herb pots?|调料|香料|油瓶|调味|香草盆
厨具与挂杆|厨房、备餐区|挂杆、砧板或台面一侧|cutting board|chop\w* board|cookware|frying pan|skillet|pots? and pans?|kitchen knife|saucepan|kitchen rail|utensils?|spatula|knife rack|砧板|菜板|锅|厨具|木勺|厨房挂
花器与插花|餐厅、床头、玄关|低花钵或单枝高瓶，避开视线|vases?|bouquet\w*|flowers?|flower ?pots?|floral|tulips?|sunflower|orchid|daisy|花瓶|花器|雏菊|野花|花钵|插花|花束|花盆
悬吊与藤蔓|窗边、走廊、客厅|上悬垂落，避开门窗开启面|vines?|hanging (?:plant|basket|pot|fern)|ivy|爬藤|垂藤|吊藤|吊盆|吊篮|悬吊绿植
盆景与植物|客厅、阳台、玄关|落地高植与台面矮景分开|bonsai|terrarium|succulent\w*|cactus|cacti|plant(?:s|er)?|ferns?|palm|rubber tree|sapling|seedling|盆景|盆栽|绿植|蕨|龟背竹|虎尾兰|苔景|文人松|橡皮树|棕榈
窗帘与帷幔|卧室、客厅、茶室|窗框两侧或窗楣，保留采光|curtain\w*|blinds|drapes?|awning|窗帘|窗纱|帷幔|百叶帘
地毯与地垫|客厅、卧室、玄关|茶几中心、床侧或门前|carpets?|rugs?|doormat|door mat|bath mat|地毯|脚垫|门垫|地垫|床边毯
靠垫与织物|卧室、客厅、阅读角|座位、床尾或叠毯架|pillow\w*|cushion\w*|blanket\w*|duvet|bedspread|tablecloth|靠垫|抱枕|叠毯|盖毯|桌布|软垫
镜子与梳妆|玄关、卧室、卫浴|镜面靠墙，妆品收在小盘|mirrors?|makeup|cosmetics|perfume|镜子|梳妆|镜面|香水
毛巾与洗护|卫浴、洗衣间|洗手台、毛巾杆、层架|towels?|soap|shampoo|toothbrush\w*|bath salt|toilet paper|diffuser|浴巾|卷巾|毛巾|皂|洗护|浴盐|香薰
画作与墙饰|客厅、楼梯间、卧室|实墙成组，主次有别|paintings?|posters?|art print|picture\w*|photo frame|portraits?|tapestry|wall art|壁挂|挂画|画框|相框|装饰画|挂毯
钟表与计时|书房、玄关、起居室|墙钟、座钟或落地钟三选一|clock\w*|hourglass|sundial|钟|沙漏|日晷
风铃与悬挂饰|窗边、门廊、院落|梁下或窗侧，避开门扇|fishnet strung up|wind ?chime\w*|bells?|dreamcatcher|mobile decor|风铃|铃铛|捕梦网
灯笼与烛饰|餐厅、壁炉旁、玄关|烛台小组或悬挂，发光另核算|candles?|candlestick\w*|candelabra|tiki torch|lantern\w*|烛|灯笼|提灯
节庆与派对|门厅、商铺、活动区|节日启用，限一处主景|christmas|xmas|halloween|easter|wreath\w*|garlands?|balloons?|party|snowman|presents?|节庆|圣诞|万圣|彩旗|气球|花环
珠宝与矿物|收藏室、书房、商铺|小展柜或有边托盘|gemstones?|crystals?|jewel\w*|troph\w*|treasure chest|medals?|宝石|水晶|珠宝|奖杯|奖牌
雕像与摆件|客厅、玄关、展厅|壁龛、端景台或独立底座|statues?|sculpture\w*|bust|statuette|ornament\w*|snow ?globe|雕塑|雕像|摆件|摆饰|雪景球
标本与考古|研究所、专题展厅|有主题的独立展台|fossils?|skeleton\w*|skulls?|specimen\w*|化石|标本|骨骼|头骨
宠物与饲养|住宅、宠物店、庭院|宠物角或檐下，避免混入餐具|pet \w+|dog (?:bowl|bed|house)|cat (?:bed|tree|tower|bowl)|bird ?(?:house|cage)|chew toy|宠物|狗窝|猫窝|猫爬架|鸟笼|鸟屋
药剂与实验|研究所、诊疗区、魔法主题|柜格或工作台，远离食物|potion\w*|alchem\w*|beaker\w*|flasks?|test tube\w*|pill bottle|药剂|药水|试管|烧杯
衣帽与挂钩|玄关、卧室、更衣区|挂钩、衣架、鞋架|coat (?:rack|hook)|hanger\w*|hat stand|shoe rack|衣架|挂钩|衣帽|鞋架
屏风与隔断|玄关、过厅、起居室|入口侧边，保留通行与透光|room divider|folding screen|partition|屏风|隔断
"""
# Exact source category matches only. Mixed-use groups remain a separate filter.
GROUPS = r"""
鱼缸与水景|
壁炉与炉边|壁炉 壁炉与烟道
乐器与琴架|乐器
唱片与音响|影音与广播
玩偶与布偶|玩偶 玩偶与毛绒
球类与运动|运动与健身
积木与微缩模型|玩具与模型
棋盘与桌游|娱乐与游戏
相机与旅行纪念|包袋与行李
地图与科学仪器|教学与科学仪器
画材与创作|绘画与创作器具
书刊与阅读|书籍与纸品
文具与信件|书写与纸品 邮件与信箱
菜品与饮品|食物与饮品
餐具与桌面布置|餐厨小品 餐具与厨具
花器与插花|花盆与花器
盆景与植物|植物 花卉与绿植
窗帘与帷幔|窗帘与遮阳
地毯与地垫|地毯与地垫
靠垫与织物|软装与织物 软垫与靠枕
镜子与梳妆|镜面与梳洗镜 梳妆家具
毛巾与洗护|清洁与日化
画作与墙饰|墙面陈设 挂画与墙饰
钟表与计时|时钟与计时
节庆与派对|节庆与派对装饰 节庆装饰
珠宝与矿物|贵重品与收藏
雕像与摆件|雕塑与雕刻 装饰摆件
标本与考古|骨骼与标本
宠物与饲养|宠物用品 宠物与饲养器具
药剂与实验|药剂与炼金物件 医疗与实验器具
衣帽与挂钩|衣饰与穿戴
屏风与隔断|隔断 隔断与屏风
"""

EXTRA = r"""
专题造型|角色与生物造型 系列或主题物件 特殊道具 门户与传送造型|展厅、主题店|专用展柜，先确认造型
纪念陈设|宗教与纪念物|纪念空间|独立壁龛，核对场景
武备与收藏|武器与护具造型|道馆、专题展厅|挂架或专用展示柜
庭院景物|园林与树木 自然景物 户外小品 农事物件|庭院、露台|户外端景或檐下
标牌与图形|展示与标识 标志与图形 标识与告示|商铺、门厅|门侧、墙面或展示架
暖炉与火盆|火盆与火焰|庭院、主题厅|隔离摆位，复核发光
造型灯具|灯饰 灯具与光饰 吊灯 路灯与户外灯|室内、庭院|核对承托、发光和净高
展示架与收纳|收纳 杂物收纳 架与搁板 柜与抽屉 展架与支托 箱与容器 床头柜|客厅、卧室、书房|高低柜交替，留空格
餐厨设备|烹饪 厨房与食物 厨房电器 冷藏 冷藏设备 吧台与柜台 商铺与摊位|厨房、商铺|操作带或服务台，保留工作面
桌椅与床榻|沙发 床 桌几 椅凳 书桌|起居室、餐厅、卧室|按功能区选主件，禁跨区混放
影音与数码|电视与音响 电视与电视柜 电脑与外设 电子设备|客厅、书房、店铺|桌角或专用设备台
工坊与交通|工具与器具 交通工具与部件 机械与工业部件 管道与机械|工坊、主题店|专用工具墙、模型台或室外
门窗细部|门与门套 窗与天窗 墙体与门拱 围护与扶手 围护与栏杆|玄关、过厅|配合原建筑，先核对门窗
卫浴与洗衣设备|洗浴 水槽与洗面 卫浴与洁具 洗衣与布艺 洗衣设备 坐便|洗衣间、卫浴|靠管线布置，留使用面
"""
# Explicit key assignment for every bundled item; no inference from brand names.
NATIVE = """
鱼缸与水景 aquarium
壁炉与炉边 hearth
乐器与琴架 upright_piano guitar_stand wall_lute
唱片与音响 table_radio turntable record_rack
玩偶与布偶 rag_bear felt_bunny
球类与运动 patch_ball kit_rack
积木与微缩模型 play_shelf toy_train wood_blocks
棋盘与桌游 chess
相机与旅行纪念 camera postcard_line
地图与科学仪器 globe
针线与手作 sewing_kit
书刊与阅读 books ladder_books book_stack reading_tower shelf
文具与信件 key_board mail_tray pencil_cup writing pin_board
茶咖与杯壶 keepsakes kettle mug_rail water_set cup_shelf display tray serving_cart
糕点与烘焙 bread_board tea_duo toast_setting baking_set
水果与食材 market_crate fruit_bowl
菜品与饮品 rice_setting supper_plate
调味品与瓶罐 spice_jars spice_wall bottles herb_pots chive_crock mint_bowl
厨具与挂杆 kitchen_rail chop_board utensil_pot tea_towels
花器与插花 bloom_dish flowers bud_vase
悬吊与藤蔓 vine flower_hanger fern_basket pearl_vine
盆景与植物 plant rubber_tree sansevieria fan_palm tiered_fern table_bonsai terrarium
窗帘与帷幔 gingham_curtain curtain voile_curtain
地毯与地垫 service_mat runner welcome double_welcome mat
靠垫与织物 blankets floor_basket
镜子与梳妆 mirror
毛巾与洗护 towels towel_shelf linen_rolls soap_set
画作与墙饰 picture art_print gallery keepsake_shelf
钟表与计时 clock
衣帽与挂钩 robe_hooks
展示架与收纳 blue_drawers cane_cabinet ceramic_tower console endtable larder louvre_wardrobe nightstand nightstand_opal nightstand_books sideboard tower wardrobe basket
餐厨设备 oven enamel_range french_fridge fridge icebox island
桌椅与床榻 armchair bed single_bed chair coffee coffee_compact cloud linen_armchair linen_chair linen_sofa linen_settee quilt_bed reed settee sofa table willow
影音与数码 tv
门窗细部 lattice_door oak_door
卫浴与洗衣设备 alcove_shower bath_tub basin cedar_tub compact_wc rain_shower shower sink wash_unit wc
"""
SCENES = dict(zip("media conversation sleep study reading cooking prep dining wash laundry conference presentation care counter training equipment circulation".split(),
                  "客厅 会客 卧室 书房 阅读 厨房 备餐 餐厅 卫浴 洗衣 会议 展示 诊疗 前台 训练 器械 过厅".split()))
info, by_cat, patterns, mixed = {}, {}, [], set()
for line in TAXONOMY.strip().splitlines():
    group, scene, location, rx = line.split("|", 3)
    info[group] = (scene, location)
    patterns.append((group, re.compile(r"(?<![a-z0-9])(?:" + rx + r")(?![a-z0-9])", re.I)))
for line in GROUPS.strip().splitlines():
    group, categories = line.split("|")
    by_cat.update(dict.fromkeys(categories.split(), group))
for line in EXTRA.strip().splitlines():
    group, categories, scene, location = line.split("|")
    info[group] = (scene, location)
    by_cat.update(dict.fromkeys(categories.split(), group))
    if group in ("展示架与收纳","餐厨设备","桌椅与床榻","影音与数码","工坊与交通","门窗细部","卫浴与洗衣设备"):
        mixed.add(group)
native = {k: line.split()[0] for line in NATIVE.strip().splitlines() for k in line.split()[1:]}
MAIN, DUAL, OLD, UNKNOWN, FUNCTION = "装饰陈设", "功能兼装饰", "装饰待复核", "待核实", "功能或结构"
BUNDLE, LOCAL, PUBLIC = "随包可选", "本地参考", "公开目录参考"
fields = "来源 标识 名称 归类 细分 推荐区域 位置建议 依据 原分类 原装饰分 检索标签 推荐风格".split()


def read(p):
    return json.loads(p.read_text(encoding="utf-8"))


def classify(item):
    cat = item["category"]
    name = unicodedata.normalize("NFKC", item["name"]).lower().replace("_", " ").replace("-", " ")
    if item.get("source") == "同名历史款" and cat in by_cat:
        return by_cat[cat], "同名历史款"
    if cat in ("测试或未命名", "构件或模型部件"):
        return None, "需核对完整性"
    if re.search(r"aquarium|fish ?tank|鱼缸|水族箱",name):
        return "鱼缸与水景", "水景名称，复核整件或配件"
    if "fireplace" in name:
        return "壁炉与炉边", "名称"
    if "奖杯" in name:
        return "珠宝与矿物", "名称"
    if cat in ("地毯与地垫","窗帘与遮阳","沙发","椅凳","吊灯","玩偶","玩偶与毛绒","床","武器与护具造型","宠物用品","宠物与饲养器具"):
        return by_cat[cat], "原分类"
    if re.search(r"hanging (?:flower|pot|plant)|垂花",name):
        return "悬吊与藤蔓", "名称"
    if re.search(r"dog bowl|cat toy|chew toy|pet bed|cat tree|dog bed", name):
        return "宠物与饲养", "宠物用途"
    if re.search(r"snow ?globe|snowdome", name):
        return "雕像与摆件", "名称"
    if re.search(r"skull|skeleton|fossil", name):
        return "标本与考古", "名称"
    if re.search(r"pill bottle|potion|alchem", name):
        return "药剂与实验", "名称"
    if re.search(r"coffee table|tea table|cupboard|table lamp|floor lamp|desk lamp|chair|sofa|curtain rod", name) and cat in by_cat:
        return by_cat[cat], "家具用途"
    for group, pattern in patterns:
        if pattern.search(name):
            return group, "名称"
    if cat in by_cat:
        return by_cat[cat], "原分类"
    return None, "待核实"


def annotate(row):
    # Preserve the original score and all source tags. A secondary role is
    # searchable even when the legacy style profile missed its decor score.
    group, category = row["group"], row["category"]
    if category in ("测试或未命名", "构件或模型部件"):
        kind = "待核实"
    elif group in mixed:
        kind = "功能兼装饰" if row["decor"] or category not in {
            "坐便", "洗浴", "冷藏", "冷藏设备", "洗衣设备", "水槽与洗面", "烹饪",
            "围护与扶手", "围护与栏杆", "墙体与门拱", "窗与天窗", "门与门套"
        } else "功能或结构"
    elif group in info:
        kind = "装饰陈设"
    elif row["decor"]:
        kind = "装饰待复核"
    else:
        kind = "待核实"
    row["decor_role"] = kind
    if kind in ("装饰陈设", "功能兼装饰", "装饰待复核"):
        row["tags"] = list(dict.fromkeys([*row["tags"], "装饰", kind]))
    return row


def entries(data):
    models = read(ROOT / "src/collection.json")
    rules = read(ROOT / "src/scenes.json")
    profiles = read(ROOT / "src/profiles.json")
    if set(models) != set(native):
        raise ValueError(set(models) ^ set(native))
    for k,group in native.items():
        by_cat[rules[k]["label"]] = group
    digests = {x["sha256"] for x in models.values()}
    for k, model in models.items():
        r = rules[k]
        yield BUNDLE, k, dict(name=model["name"]+" · "+r["label"], profile=profiles[k],
            area="、".join(SCENES[t] for t in r["zones"]), category=model["layer"], tags=r.get("on", []), size=model['size'], height=model['height_px'])
    for x in read(data / "本地逐件核对.json"):
        if x["sha256"] not in digests:
            yield LOCAL, x["sha256"][:16], x
    for x in read(data / "公开目录.json"):
        yield PUBLIC, str(x["id"]), x


def row(src, key, item):
    profile = item["profile"]
    decor = profile["uses"].get("decor", 0)
    styles = profile["styles"]
    if src == BUNDLE:
        group, basis = native[key], "随包模型键"
    else:
        group, basis = classify(item)
    fallback = (item.get("area") or "待核实", "先核实模型、用途及承托")
    area, where = info.get(group, fallback)
    if src == BUNDLE:
        area = item["area"]
        where = {"wall":"墙挂","floor":"落地","ceiling":"悬吊","tabletop":"台面","rug":"地面"}.get(item["category"],item["category"])+" · "+where
    row_info=annotate(dict(group=group or item["category"],category=item["category"],decor=decor,tags=item.get("tags", [])))
    kind = row_info["decor_role"]
    tags = row_info["tags"]
    if src==BUNDLE and not decor:
        kind=FUNCTION
        tags=item.get("tags", [])
    if src == BUNDLE:
        w,h,d=item["size"]
        layer=item["category"]
        if layer=="floor":
            scale="大件" if w*d>=2 and (w*h*d>=4 or item["height"]>=24) else "中小件"
        else:
            scale={"tabletop":"台面小品","ceiling":"悬吊","rug":"织物","wall":"墙面"}.get(layer,layer)
        where=f"{scale} · {w}×{h}×{d} 格 · 高 {item['height']} px · "+where
    return [src, key, item["name"], kind, group or item["category"], area, where, basis,
            item["category"], decor, " ".join(tags)[:500],
            " / ".join(sorted(styles, key=styles.get, reverse=True)[:2])]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data", type=Path)
    parser.add_argument("out", type=Path)
    a = parser.parse_args()
    rows = [row(*entry) for entry in entries(a.data)]
    if len(set((r[0],r[1]) for r in rows)) != len(rows):
        raise ValueError("Duplicate source and id")
    a.out.mkdir(parents=True, exist_ok=True)
    totals = Counter(r[3] for r in rows)
    counts = Counter(r[0] for r in rows)
    intro = " · ".join(f"{k} {v:,}" for k,v in counts.items())
    note = "按本地目录快照、名称及原分类初筛。相同造型可能有多个 ID。参考项未逐件看图，需另核模型、尺寸、授权及支撑。随包可选仍受房间和摆位限制。"
    md = ["# 沉浸家具装饰选材", "", intro, "", note, "",
          " / ".join(f"{k} {totals[k]:,}" for k in [MAIN,DUAL,OLD,UNKNOWN,FUNCTION]), "",
          "先划板块并安放必需品，再按空间余量选择至多一处主景和有承托的小物。普通桌椅、厨卫设备单列，不能抵扣装饰验收。目录关键词可能命中零件、变体或同名物。旧装饰分保留原始值，不能作为自动调用依据。", "",
          "|类别|候选记录|随包|建议位置|目录原名举例|","|---|---:|---:|---|---|"]
    for k,(scene,place) in info.items():
        subset = [r for r in rows if r[4]==k and r[3] in (MAIN,DUAL)]
        samples = list(dict.fromkeys(r[2] for r in subset if r[0] == PUBLIC and
                         not re.search(r"poop|blood|test|lagproof|puzzle|shit|skull|symbol|\bhl2\b",r[2],re.I)))[:3]
        md.append(f"|{k}|{len(subset)}|{sum(r[0]==BUNDLE for r in subset)}|{scene} · {place}|"+
                  "、".join(samples).replace("|","｜").replace("\n"," ")+"|")
    md.extend(["","## 随包逐件对照","","每行列出实际模型键。房间为优先场景，最终以该版应用的场景规则、承托关系及复核为准。","",
               "|用途|细分|名称|模型键|优先场景|","|---|---|---|---|---|"])
    for r in sorted((r for r in rows if r[0]==BUNDLE),key=lambda x:(x[3],x[4],x[1])):
        md.append(f"|{r[3]}|{r[4]}|{r[2].split(' · ')[-1]}|"+chr(96)+r[1]+chr(96)+f"|{r[5]}|")
    (a.out/"装饰选材清单.md").write_text("\n".join(md)+"\n",encoding="utf-8")
    (a.out/"沉浸家具全目录.json").write_text(json.dumps([dict(zip(fields,r)) for r in rows],ensure_ascii=False),encoding="utf-8")
    with (a.out/"沉浸家具全目录.csv").open("w",encoding="utf-8-sig",newline="") as f:
        out=csv.writer(f)
        out.writerow(fields)
        for r in rows:
            out.writerow(["'"+v if isinstance(v,str) and v.lstrip().startswith(("=","+","-","@")) else v for v in r])
    index = HTML.replace("@intro@",intro).replace("@note@",note).replace("@rows@",json.dumps(rows,ensure_ascii=False).replace("<",r"\u003c"))
    (a.out/"装饰选材库.html").write_text(index,encoding="utf-8")
    print(intro, totals, len(info), Counter(r[3] for r in rows if r[0]==BUNDLE))

HTML = """<!DOCTYPE html><html lang=zh-CN><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<title>MAIdesign · 沉浸家具选材</title>
<style>
*{box-sizing:border-box}body{background:#f6f4ef;color:#243c34;margin:0;font:15px/1.65 "Microsoft YaHei",sans-serif}
main{max-width:1360px;margin:auto;padding:32px 4%}h1{font:700 34px/1.35 Georgia,"SimSun",serif;margin:6px 0}
small{color:#935628;letter-spacing:1px}p{margin:8px 0}aside{color:#56645d;font-size:13px}
header{background:#f6f4ef;position:sticky;top:0;padding:18px 0 10px}section,nav{display:flex;gap:8px;flex-wrap:wrap;align-items:center}
nav{margin-top:10px}input,select,button{font:inherit;background:white;color:inherit;border:1px solid #c5ccc3;border-radius:7px;padding:7px 12px;max-width:100%}
input{flex:1;min-width:min(100%,235px)}button{cursor:pointer;color:white;background:#255749}button:disabled{opacity:.5}strong{margin-right:auto}
article{overflow:auto}table{border-collapse:collapse;width:100%;text-align:left;min-width:850px}th{background:#dfe7df}th,td{padding:11px 14px;vertical-align:top;border-bottom:1px solid #d7ded6}
td:nth-child(1){width:29%;overflow-wrap:anywhere;font-weight:600}td:nth-child(2){width:16%}td:nth-child(3){width:21%}tr:nth-child(odd){background:#fffefa}
span{display:block;font-weight:400;color:#68766b;font-size:12px}b{color:#914a28}@media(max-width:650px){header{position:static}main{padding:18px 3%}}
</style><main><small>MAIdesign　/　材料室</small><h1>沉浸家具选材库</h1><p>@intro@</p><aside>@note@</aside>
<header><section><input type=search placeholder="搜名称、ID、房间、标签，如 茶杯 或 aquarium" aria-label="搜索">
<select id=kind aria-label="用途"></select><select id=type aria-label="细分"></select><select id=source aria-label="来源"></select>
<button id=clear>重置</button></section><nav><strong aria-live=polite></strong><button id=prev>上一页</button><button id=next>下一页</button></nav></header>
<article><table><thead><tr><th>名称 · 标识</th><th>细分 · 用途</th><th>推荐区域</th><th>位置建议 · 判断依据</th></tr></thead><tbody></tbody></table></article></main>
<script>
const rows=@rows@,get=s=>document.querySelector(s),input=get("input"),body=get("tbody"), prev=get("#prev"),next=get("#next");
const synonyms={"壁炉与炉边":"壁炉 火炉 炉台 柴火","鱼缸与水景":"鱼缸 水族箱","乐器与琴架":"乐器","风铃与悬挂饰":"风铃","针线与手作":"针线 手工","茶咖与杯壶":"茶具 咖啡杯 茶杯","悬吊与藤蔓":"吊植 绿植","盆景与植物":"绿植 盆栽","玩偶与布偶":"玩偶 毛绒 布偶","积木与微缩模型":"玩具 积木 模型","唱片与音响":"唱机 唱片 音响"};
const keys=rows.map(r=>(r.join(" ")+" "+(synonyms[r[4]]||"")).toLowerCase()), size=60;
let page=0, filtered=[];
const filters=[["#kind",3,"全部用途"],["#type",4,"全部细分"],["#source",0,"全部来源"]];
for(const [id,i,label] of filters){let s=get(id);s.add(new Option(label,""));let counts=new Map();
 for(let r of rows)counts.set(r[i],1+(counts.get(r[i])||0));for(let k of [...counts.keys()].sort((a,b)=>a.localeCompare(b,"zh-CN")))s.add(new Option(k+"  "+counts.get(k),k));s.onchange=search}
function search(){page=0;let terms=input.value.trim().toLowerCase().split(/\\s+/),f=filters.map(([id,i])=>[get(id).value,i]);
filtered=rows.filter((r,j)=>f.every(([k,i])=>!k||r[i]==k)&&terms.every(w=>keys[j].includes(w)));draw()}
function draw(){body.replaceChildren();get("strong").textContent=filtered.length.toLocaleString()+" 条　"+(filtered.length?page+1:0)+" / "+Math.ceil(filtered.length/size)+" 页";
prev.disabled=!page;next.disabled=(page+1)*size>=filtered.length;
for(let r of filtered.slice(page*size,page*size+size)){let tr=body.insertRow();
for(let [title,sub] of [[r[2],r[0]+" · "+r[1]],[r[4],r[3]],[r[5],r[11]],[r[6],r[7]+" · "+r[8]+" · 原装饰分 "+r[9]]]){
let cell=tr.insertCell();cell.textContent=title;let hint=document.createElement("span");hint.textContent=sub;cell.append(hint)}}}
prev.onclick=()=>{page--;draw();window.scrollTo(0,0)};next.onclick=()=>{page++;draw();window.scrollTo(0,0)};
input.oninput=search;get("#clear").onclick=()=>{input.value="";filters.forEach(([id])=>get(id).value="");search()};
get("#kind").value="陈设候选";search()
</script></html>"""

if __name__=="__main__":
    main()
