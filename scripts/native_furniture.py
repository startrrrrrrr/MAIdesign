"""Original pixel-scale Immersive Furniture designs. Write the native NBT, not a voxel mock-up."""
import math
import struct
import json
from hashlib import sha256
from pathlib import Path

class Byte(int):
    pass

def string(s):
    data = s.encode("utf-8")
    return struct.pack(">H", len(data)) + data

def kind(v):
    return {Byte:1, int:3, float:5, str:8, list:9, dict:10}[type(v)]

def nbt(v):
    if isinstance(v, dict):
        return b"".join(bytes([kind(t)]) + string(k) + nbt(t) for k,t in v.items()) + b"\x00"
    if isinstance(v, list):
        return struct.pack(">Bi",kind(v[0]) if v else 0,len(v)) + b"".join(map(nbt,v))
    if isinstance(v,str):
        return string(v)
    return struct.pack({1:">b",3:">i",5:">f"}[kind(v)], v)

oak = "stripped_oak_wood"
walnut = "dark_oak_planks"
wood = "spruce_planks"
ivory = "smooth_sandstone"
stone = "smooth_quartz"
brass = "gold_block"
kiln = "terracotta"
ink = "black_concrete"
sage = "green_terracotta"
iron = "iron_block"

class Design:
    def __init__(self, pool, alias, name, size, tag, layer="floor"):
        self.parts=[]
        self.size=size
        pool[alias]=(self,name,tag,layer)
    def box(self, material, x,y,z,a,b,c):
        assert all(0<=i<j<=16*s for i,j,s in zip((x,y,z),(a,b,c),self.size))
        tone = {k:0.0 for k in ("Saturation","Contrast","Brightness","Roundness","Value","Hue")}
        surface = dict(Transparency="SOLID",Margin=4,LightEffect=tone,Wrap="EXPAND",Axis="X",Source="minecraft:"+material)
        self.parts.append(dict(Type="element",BakedTextures={},Material=surface,Color=-1,Mask=3,
                     To=list(map(float,(a,b,c))),BakedTexture={},From=list(map(float,(x,y,z))),
                     Emission=0,Rotation=0.0,Axis="y"))
    def seat(self,x,y,z):
        self.parts.append(dict(Type="player_pose",Color=-1,Mask=3,To=[float(x+4),float(y+1),float(z+4)],
                               From=[float(x-4),float(y-1),float(z-4)],Emission=0,Rotation=180.0,Axis="y",
                               PlayerPose={"Pose":"SITTING"}))
    def payload(self,name,tag,tags):
        x,y,z=self.size
        fields=dict(Tags=list(dict.fromkeys(["maidesign",tag,*tags])),SizeZ=z,SizeY=y,Dependencies=[],ToggleLight=Byte(0),
                    ToggleWithRightClick=Byte(0),ContentID=-1,InventorySize=0,Name=name,Author="MAIdesign",
                    Elements=self.parts,SizeX=x,Sources=[],OriginalAuthor="MAIdesign",LightLevel=0,Tag=tag)
        return b"\x0a\x00\x00"+nbt(fields)

def flowers(b,x,y,z,s):
    b(kiln,x-2*s,y,z-2*s,x+2*s,y+4*s,z+2*s)
    b("red_terracotta",x-2.5*s,y+3*s,z-2.5*s,x+2.5*s,y+4*s,z+2.5*s)
    for dx,dz,h,m in [(-2,0,9,sage),(2,1,8,"moss_block"),(0,-2,11,"green_wool")]:
        b(sage,x-.4*s,y+4*s,z-.4*s,x+.4*s,y+(h-1)*s,z+.4*s)
        b(m,x+(dx-1.6)*s,y+(h-4)*s,z+(dz-1.5)*s,x+(dx+1.6)*s,y+h*s,z+(dz+1.5)*s)
    b("pink_wool",x-s,y+10*s,z-2*s,x+s,y+12*s,z)

def volumes(b,x,y,z,n):
    for i in range(n):
        xx=x+i*2.7
        h=[8,10,7,9,10,8][i%6]
        b([sage,"cyan_terracotta","brown_terracotta",kiln,"red_terracotta",walnut][i%6],xx,y,z,xx+2.5,y+h,z+6)
        b(ivory,xx+.25,y+h-2,z-.1,xx+2.25,y+h-1.5,z+.1)

def collection():
    pool={}
    # Shadow gaps, plinths, pulls, paired panels and continuous work surfaces.
    for alias,name,width,h,tag in [
            ("sideboard","Linen sideboard",2,16,"storage"),("island","Oak preparation island",2,16,"kitchen"),
            ("wardrobe","Brass-handled wardrobe",2,32,"bedroom"),("sink","Enamel washstand",1,16,"bathroom"),
            ("oven","Iron range",1,16,"kitchen"),("endtable","Single drawer",1,16,"storage")]:
        b=Design(pool,alias,name,(width,h//16,1),tag).box
        w=width*16
        b(walnut,1,0,2,w-1,2,15)
        b(wood,0,2,1,w,h-2,16)
        for x in range(0,w,8):
            b(iron if alias=="oven" else oak,x+.25,2.4,.4,x+7.75,h-2.4,1.3)
            b(brass,x+3,h-5,0,x+5,h-4,.5)
        if alias=="sink":
            b(stone,0,14,0,16,15,16)
            for x in (0,14): b(stone,x,15,0,x+2,16,16)
            for z in (0,13): b(stone,2,15,z,14,16,z+3)
            b("light_blue_terracotta",2,15,3,14,15.2,13)
            b(iron,6,15,13,10,16,15)
        elif alias=="oven":
            b(ink,2,4,0,14,10,.5)
            b(iron,1,10,0,15,11,.75)
            b("polished_andesite",0,14,0,16,15.5,16)
            for x in (1,9):
                for z in (1,9): b(ink,x,15.5,z,x+6,16,z+6)
        else:
            b(stone if alias=="island" else walnut,0,h-2,0,w,h,16)
    for width,key in [(4,"coffee"), (2,"coffee_compact")]:
        tea_group(pool,key,width)
    b=Design(pool,"books","Library with sliding doors",(2,2,1),"study").box
    b(walnut,0,0,14,32,32,16)
    for x in (0,30): b(wood,x,0,3,x+2,32,15)
    for y in (0,8,19,30): b(oak,0,y,2,32,y+1.5,16)
    for x in (1,16):
        b(wood,x,1.5,3,x+15,8,15)
        b(brass,x+7,4,2,x+9,5,3)
    volumes(b,2,9.5,5,9)
    volumes(b,8,20.5,5,8)
    b=Design(pool,"wc","Porcelain suite",(1,2,1),"bathroom").box
    b(stone,4,0,3,12,8,14)
    b(stone,2,6,1,14,9,15)
    b("light_gray_concrete",3,9,2,13,9.5,11)
    b(stone,2,9,11,14,18,16)
    b(iron,6,18,12,10,18.5,14)
    b=Design(pool,"shower","Rain shower with cedar slats",(2,3,2),"bathroom").box
    b(stone,0,0,0,32,1,32)
    for x in range(1,29,4): b(oak,x,1,1,x+3.5,1.5,30)
    for x in (0,30):
        for z in (0,30): b(iron,x,1,z,x+2,43,z+2)
        b(iron,x,42,0,x+2,44,32)
    for z in (0,30): b(iron,0,42,z,32,44,z+2)
    b(iron,15,1,28,17,40,30)
    b(iron,15,38,16,17,40,30)
    b("polished_andesite",11,37,11,21,38,21)
    b(iron,12,18,27,20,20,30)
    b(stone,2,14,25,11,15,32)
    for x in (3,7): b(sage,x,15,27,x+2,20,29)
    for alias,tag,name in [("shelf","living","Hanging herb ledge"),("picture","living","Evening hills in oak"),
                          ("mirror","bathroom","Bevelled brass mirror"),("towels","bathroom","Hanging linens")]:
        b=Design(pool,alias,name,(2,1,1),tag,"wall").box
        if alias=="shelf":
            b(wood,0,2,6,32,3.5,16)
            for x in (3,27):b(walnut,x,0,12,x+2,3,16)
            flowers(b,7,3.5,11,.95)
            volumes(b,15,3.5,8,5)
        elif alias=="towels":
            b(iron,2,12,12,30,13,16)
            for x,m in [(4,ivory),(17,"white_wool")]:
                b(m,x,2,10,x+10,14,12)
                b(sage,x,4,9.5,x+10,5,10)
        else:
            b(walnut,0,0,14,32,16,16)
            b(brass,1,1,13.5,31,15,14)
            b("light_blue_concrete" if alias=="mirror" else ivory,1.5,1.5,13,30.5,14.5,13.6)
            if alias=="picture":
                b("orange_terracotta",22,9,12.5,26,13,13)
                for x,h in enumerate([4,6,8,10,9,8,7,6,5,5,6,7,8,7]):
                    b(sage,2+2*x,2,12.4,4+2*x,h,13)
                b("cyan_terracotta",2,2,12,30,4,13)
    b=Design(pool,"plant","Potted camellia",(1,2,1),"living").box
    flowers(b,8,0,8,2)
    b=Design(pool,"flowers","Small arrangement",(1,1,1),"living","tabletop").box
    flowers(b,8,0,8,1.1)
    b=Design(pool,"writing","Notebook and pencils",(1,1,1),"study","tabletop").box
    b(walnut,1,0,2,11,1.5,13)
    b(ivory,2,1.5,2,10,2,12)
    b(kiln,11,0,9,15,5,13)
    for x,h in ((12,11),(13,8),(14,10)):b(oak,x,5,10,x+.6,h,11)
    for alias,name in [("tray","Breakfast tray"),("bottles","Ceramic cruets")]:
        b=Design(pool,alias,name,(1,1,1),"kitchen","tabletop").box
        b(wood,1,0,2,15,1,14)
        for x,z,m,h in [(3,6,stone,10),(9,4,sage,8)]:
            if alias=="tray":
                b(ivory,x-1,1,z-1,x+5,1.6,z+5)
                b(stone,x,1.6,z,x+4,5,z+4)
                b(walnut,x+.5,5,z+.5,x+3.5,5.2,z+3.5)
                b(stone,x+4,2,z+1,x+5.25,4,z+2.5)
            else:
                b(m,x,1,z,x+4,h,z+4)
                b(m,x+1,h,z+1,x+3,h+2,z+3)
                b(oak,x+1,h+2,z+1,x+3,h+3,z+3)
    for key,name,width,tone in [("runner","Woven bedside runner",2,"yellow_terracotta"),
            ("mat","Washstand mat",1,sage), ("welcome","Threshold weave",1,"brown_wool"),
            ("double_welcome","Double threshold weave",2,"brown_wool"),
            ("service_mat","Service position",1,"cyan_terracotta")]:
        b=Design(pool,key,name,(width,1,1),"living","rug").box
        w=width*16
        b("white_wool",.5,0,1,w-.5,.55,15)
        b(tone,1.5,.55,2,w-1.5,.7,14)
        for x in (3,w-4): b("white_wool",x,.7,2,x+1,.78,14)
        for x in (0,w-.5):
            for z in range(2,14,2): b("white_wool",x,0,z,x+.5,.35,z+1)
    b=Design(pool,"vine","Suspended trailing ivy",(1,1,1),"living","ceiling").box
    b(walnut,6,14,6,10,16,10)
    for x in (4,11): b(wood,x,8,7,x+1,15,8)
    b(kiln,4,6,4,12,10,12)
    for x,z,h in ((3,4,3),(7,10,1),(11,6,4)):
        b(sage,x,h,z,x+2,11,z+2)
        b("moss_block",x-1,h+1,z-1,x+3,h+4,z+3)
    b=Design(pool,"tower","Fluted linen tower",(1,3,1),"storage").box
    b(walnut,1,0,1,15,4,15)
    b(wood,1,4,2,15,41,15)
    for x in range(2,15,2):b(oak,x,5,1,x+1,40,2)
    b(brass,6,18,0,9,21,1)
    b(walnut,0,41,1,16,43,16)
    public_range(pool)
    linen_set(pool)
    room_details(pool)
    additions(pool)
    foliage_range(pool)
    meals(pool)
    stepped_storage(pool)
    curios(pool)
    # Original three-block upright. Front is -Z. Static display only.
    piano=Design(pool,"upright_piano","Walnut upright piano",(3,2,1),"music")
    b=piano.box
    b(walnut,1,1,7,47,30,15)
    b(wood,0,29,6,48,31,16)
    b(ink,1,30.7,6.5,47,31.3,15.5)
    b(walnut,1,12,0,47,14,8)
    for x in (1,44):
        b(walnut,x,1,1,x+3,17,8)
        b(wood,x,0,0,x+3,2,15)
        b(brass,x+.25,10,1,x+2.75,11,2)
    for x in (4,25):
        b(wood,x,18,6.3,x+19,28,7)
        b(walnut,x+.7,18.7,6,x+18.3,27.3,6.5)
    b(ink,4,13.9,.6,44,14.3,7)
    for i in range(28):
        x=4+i*40/28
        b(stone,x,14.3,1,x+1.35,15,7)
        if i%7 in (0,1,3,4,5):
            b(ink,x+1.04,15,3.3,x+1.78,15.8,7)
    b(brass,4,16,6.1,44,16.35,7)
    b(walnut,15,18,4.2,33,18.7,7)
    b(brass,22,20,5.5,26,21,6.5)
    for x in (20,23.5,27): b(brass,x,1,3,x+1.5,2,7.2)
    return pool

def room_details(pool):
    # Wall rails occupy the back of a supported voxel. The working plane stays clear.
    b=Design(pool,"kitchen_rail","Copper rail with utensils and gingham towel",(2,1,1),"kitchen","wall").box
    for x in (1,29): b(wood,x,11,11,x+2,15,16)
    b(brass,1,12,10,31,13,11)
    for i,x in enumerate((4,9,14)):
        b(iron,x,6,9.6,x+1,13.5,10.6)
        b(wood,x-.4,7,9.45,x+1.4,11,10.7)
        b(iron,x-1.4,2+i,9,x+2.4,6.5,11)
        if i==1:
            for dx in (-.7,.4,1.5): b(ink,x+dx,3.6,8.94,x+dx+.35,5.6,9)
    b("white_wool",19,1,9,28,13.6,10)
    for x in (20,24): b("red_terracotta",x,1,8.8,x+1.5,13.6,9)
    for y in (2,6,10): b("red_terracotta",19,y,8.65,28,y+1.3,8.8)
    b=Design(pool,"cup_shelf","Hanging mugs and spice pots",(2,1,1),"kitchen","wall").box
    b(oak,0,7,6,32,8.5,16)
    for i,x in enumerate((2,9,16,23)):
        b(iron,x+2,5,11,x+3,7,12)
        b((stone,sage,ivory,kiln)[i],x,1,9,x+4,5.5,13)
        b(wood,x+4,2,10,x+5.7,5,11)
        b((ivory,kiln,stone,sage)[i],x,8.5,9,x+5,13+(i%2),14)
        b(walnut,x,13+(i%2),9,x+5,14+(i%2),14)
        b(ivory,x+1,10,8.8,x+4,12,9)
    b=Design(pool,"gallery","Botanical prints and snapshots",(2,1,1),"living","wall").box
    for x,y,w,h in ((1,2,8,10),(11,4,10,11),(23,3,8,8)):
        b(wood,x,y,14,x+w,y+h,16)
        b(ivory,x+.8,y+.8,13.6,x+w-.8,y+h-.8,14)
        b(sage,x+2,y+2,13.4,x+w-2,y+3.7,13.7)
        b("orange_terracotta",x+3,y+h-4,13.25,x+5,y+h-2,13.6)
    b=Design(pool,"keepsake_shelf","Small framed photograph and posy",(1,1,1),"living","wall").box
    b(oak,0,1,5,16,2.5,16)
    b(wood,1,2.5,12,8,12,15)
    b(ivory,1.7,3.2,11.7,7.3,11.3,12)
    b(sage,2.6,4,11.5,6.5,8,11.7)
    flowers(b,12,2.5,11,.9)

    # Counter vignettes. Geometry and clean-space fractions are kept together in the catalog.
    b=Design(pool,"bread_board","Sliced loaf on a maple board",(1,1,1),"kitchen","tabletop").box
    b(oak,1,0,2,15,1,14)
    b(kiln,2,1,5,9,4.5,11)
    b("yellow_terracotta",2.5,4.5,5.5,8.5,5.4,10.5)
    for x in (3,5,7):b(ivory,x,5.4,6,x+.6,5.6,10)
    for x in (10,12):b(ivory,x,1,5,x+1.6,4.5,11)
    b=Design(pool,"fruit_bowl","Stoneware fruit bowl",(1,1,1),"kitchen","tabletop").box
    b(kiln,5,0,5,11,1,11)
    b(stone,3,1,3,13,3,13)
    for x,z,y,m in ((4,4,3,"red_terracotta"),(8,4,3,sage),(6,8,3,"yellow_terracotta"),(7,6,6,"red_terracotta")):
        b(m,x,y,z,x+3.5,y+3.5,z+3.5)
        b(walnut,x+1.5,y+3.5,z+1.5,x+2,y+4.3,z+2)
    b=Design(pool,"herb_pots","Thyme and basil planters",(1,1,1),"kitchen","tabletop").box
    b(wood,2,0,4,14,1,12)
    for x,h in ((3,8),(9,12)):
        b(kiln,x,1,6,x+4,5,10)
        b(sage,x+1.5,5,7.5,x+2.5,h,8.5)
        for y in range(5,h,2): b("moss_block",x-.5,y,6,x+4.5,y+1.4,10)
    # Thin upright blades and a broad trailing canopy give the preparation
    # area alternatives to the paired thyme pots, with different silhouettes.
    b=Design(pool,"chive_crock","Chives in a cream crock",(1,1,1),"kitchen","tabletop").box
    b(kiln,5,0,5,11,1,11)
    b(ivory,5,1,5,11,5,11)
    b(stone,4.5,4,4.5,11.5,5,11.5)
    b(walnut,5,5,5,11,5.4,11)
    for x,z,h in ((5.5,6,12),(7,7,15),(8.5,6,10),(10,7,13),(6,9,10),(8,9,13),(9.5,9.5,11)):
        b(sage,x,5.4,z,x+.65,h,z+.7)
        b("moss_block",x-.4,h-2,z,x+.8,h-1,z+.7)
    b=Design(pool,"mint_bowl","Mint in a low clay bowl",(1,1,1),"kitchen","tabletop").box
    b(stone,5,0,6,11,1,10)
    b(kiln,4,1,5,12,4,11)
    b(walnut,4.5,4,5.5,11.5,4.4,10.5)
    for x,z,h in ((5,7,6),(8,8,9),(10,6,7),(10,9,6),(6,9,7)):
        b(sage,x,4.4,z,x+.7,h,z+.65)
        b("moss_block",x-2,h-1.1,z-.8,x+.5,h,z+1.3)
        b(sage,x+.5,h-.8,z-.5,x+2.6,h+.3,z+1.2)
    b=Design(pool,"clock","Brass clock and folded note",(1,1,1),"bedroom","tabletop").box
    b(wood,3,0,6,12,2,11)
    b(brass,4,2,7,11,9,10)
    b(ivory,4.6,2.6,6.6,10.4,8.4,7)
    b(ink,7,5,6.2,7.6,7.8,6.7)
    b(ink,7,5,6.2,9.5,5.6,6.7)
    b(ivory,6,0,3,13,.3,6)
    b=Design(pool,"pencil_cup","Stationery cup and memo block",(1,1,1),"study","tabletop").box
    b(wood,3,0,6,7,5,10)
    for x,h in ((3.4,10),(4.7,12),(6,9)):b(brass,x,5,7,x+.6,h,8)
    b(sage,8,0,4,13,1,11)
    b(ivory,8,1,4,13,2,11)
    b=Design(pool,"book_stack","Clothbound books with a ribbon",(1,1,1),"study","tabletop").box
    for i,m in enumerate((sage,wood,"brown_terracotta")):
        x=2+i%2
        y=i*2
        b(m,x,y,3,x+10,y+2,12)
        b(ivory,x+1,y+.4,2.9,x+9,y+1.6,3)
    b("yellow_terracotta",5,5,2,6,5.6,4)

    b=Design(pool,"larder","Open pantry of jars and crockery",(2,2,1),"kitchen").box
    b(walnut,1,0,14,31,32,16)
    for x in (0,30): b(wood,x,0,2,x+2,32,16)
    for y in (0,10,20,30): b(oak,1,y,2,31,y+1.5,14)
    for i,y in enumerate((1.5,11.5,21.5)):
        for j,x in enumerate((3,10,17,24)):
            if (i+j)%3:
                b((ivory,kiln,sage)[(j+i)%3],x,y,5,x+5,y+6,11)
                b(oak,x,y+6,5,x+5,y+7,11)
                b(ivory,x+1,y+2,4.8,x+4,y+4,5)
            else:
                for t in range(3): b(stone,x,y+t*1.3,4,x+5.8,y+t*1.3+1,12)
    b=Design(pool,"console","Low display cabinet with linen drawers",(2,1,1),"living").box
    b(walnut,1,0,2,31,3,15)
    b(wood,0,3,1,32,14,16)
    for x in (1,16):
        b(ivory,x,4,.5,x+14,13,1)
        b(brass,x+5,9,0,x+9,10,.5)
    b(oak,0,14,0,32,16,16)
    b=Design(pool,"blankets","Blanket stand with folded quilts",(2,1,1),"bedroom").box
    b(wood,1,0,2,31,3,15)
    for x in (1,29): b(oak,x,3,2,x+2,15,15)
    for y,m in ((3,"white_wool"),(6,"brown_wool"),(9,"white_wool")):
        b(m,3,y,1,29,y+3,15)
        b("yellow_terracotta",6,y,.8,7,y+3,1)
    b=Design(pool,"basket","Woven linen hamper",(1,1,1),"bedroom").box
    b(oak,2,0,2,14,11,14)
    for y in (2,6,10):b(wood,1,y,1,15,y+1,15)
    b("white_wool",3,11,3,13,14,13)
    b("white_wool",5,8,.5,11,14,4)
    b=Design(pool,"wash_unit","Front-loading laundry unit",(1,1,1),"bathroom").box
    b(stone,0,0,1,16,16,16)
    b(iron,2,1,.5,14,13,1)
    b(ink,3,2,.25,13,12,.5)
    b("light_blue_terracotta",4,3,0,12,11,.25)
    b(iron,11,14,0,14,15,1)
    b=Design(pool,"kit_rack","Equipment rack and rolled mats",(2,2,1),"storage").box
    for x in (0,30): b(iron,x,0,2,x+2,31,14)
    for y in (0,14,29):b(wood,0,y,2,32,y+2,15)
    for x in (3,10,17,24):
        b("gray_wool",x,2,4,x+5,14,12)
        b("orange_terracotta",x,8,3.8,x+5,10,4)
        b(iron,x,16,4,x+5,21,12)

def tea_group(pool,key,width):
    # Single continuous cloth. Only the two central cells support a table.
    w=16*width
    b=Design(pool,key,"Woven tea setting "+str(width)+"x3",(width,1,3),"living").box
    b("white_wool",.5,0,.5,w-.5,.55,47.5)
    for z in (2,45): b("yellow_terracotta",2,.55,z,w-2,.72,z+1)
    for x in (2,w-3): b("yellow_terracotta",x,.55,3,x+1,.72,45)
    for x in range(4,w-4,4):
        for z in (5,41):
            b("brown_terracotta",x,.55,z,x+2,.64,z+2)
    for z in range(2,46,2):
        for x in (0,w-.5): b("white_wool",x,0,z,x+.5,.4,z+1)
    mid=w//2
    for x in (mid-14,mid+11):
        for z in (19,26): b(walnut,x,.55,z,x+3,8,z+3)
    b(wood,mid-14,2,19,mid+14,3,29)
    b(oak,mid-16,8,18,mid+16,10,30)
    b(oak,mid-15,8,17,mid+15,10,31)
    b("white_wool",mid-10,10,17,mid+10,10.3,31)
    for x in (mid-9,mid+8): b("yellow_terracotta",x,10.3,17,x+1,10.45,31)
    for x,z in [(mid-7,21),(mid+1,24)]:
        b(ivory,x,10.3,z,x+4,10.8,z+4)
        b(stone,x+.5,10.8,z+.5,x+3.5,13.4,z+3.5)
        b(walnut,x+.8,13.4,z+.8,x+3.2,13.6,z+3.2)

def linen_set(pool):
    for key,width in [("linen_sofa",3),("linen_settee",4),("linen_armchair",2)]:
        w=width*16
        d=Design(pool,key,"Honey linen "+key[6:],(width,2,2),"living")
        b=d.box
        seating(b,w,32,"white_wool",23)
        # Contrast piping, small inset checks, a folded throw over the right arm.
        for x in (6,w-13):
            b("brown_terracotta",x,10,19.6,x+7,17,20)
            b("white_wool",x+.5,10.5,19.4,x+6.5,16.5,19.6)
            for u in (1,4):
                for y in (11,14): b("yellow_terracotta",x+u,y,19.2,x+u+2,y+2,19.4)
        b("brown_wool",w-5,15,6,w-1,15.6,18)
        b("brown_wool",w-1,5,6,w-.3,15.6,18)
        for z in range(6,18,2): b("white_wool",w-1,4,z,w-.25,5,z+1)
        for x in ([16] if width==2 else [w//2-9,w//2+9]): d.seat(x,10,13)

    d=Design(pool,"linen_chair","Oatmeal padded chair",(1,2,1),"dining")
    b=d.box
    for x in (1,13):
        for z in (1,13): b(oak,x,0,z,x+2,22 if z==13 else 8,z+2)
    b(wood,1,7,1,15,9,15)
    b("white_wool",1,9,.75,15,11.5,13)
    b("brown_terracotta",1,10,.5,15,10.65,.75)
    b(oak,1,20,12,15,23,15)
    b("white_wool",2,12,11,14,21,13)
    for x in (4,11): b("yellow_terracotta",x,16,10.5,x+1,17,11)
    d.seat(8,11.5,7)

    # A single grouped vignette for a small end table, within an 11x11 footprint.
    b=Design(pool,"keepsakes","Tea, journal and bookmark",(1,1,1),"living","tabletop").box
    b("brown_terracotta",2,0,3,13,1.6,12)
    b(ivory,2.5,.35,2.9,13,.95,11.5)
    b("yellow_terracotta",5,1.6,2,6,1.8,12)
    b("white_wool",7,1.6,4,12,2,9)
    b(stone,7.5,2,4.5,11.5,5.5,8.5)
    b(kiln,8,5.5,5,11,5.6,8)
    b(stone,11.5,3,6,13,5,7)
    # A low, single-storey bed. The pillow at local (0,0,2) ends exactly
    # at y=16 under the centre of a native PokeBlocks doll.
    b=Design(pool,"quilt_bed","Honey gingham daybed",(3,1,4),"bedroom").box
    for x in (2,42):
        for z in (2,58): b(walnut,x,0,z,x+4,4,z+4)
    b(oak,1,3,1,47,7,63)
    b(wood,1,7,60,47,16,63)
    b("white_wool",2,7,2,46,11,60)
    b("white_wool",1,11,1,47,13,32)
    for x in (1,45): b("white_wool",x,6,1,x+2,11,32)
    for x in range(2,46,4):
        for z in range(2,30,4):
            if ((x+z)//4)%2==0:
                b("brown_terracotta",x,13,z,x+4,13.12,z+4)
    b("yellow_terracotta",1,13,4,47,13.45,9)
    for z in (5,7): b("white_wool",1,13.45,z,47,13.6,z+.55)
    b("white_wool",1,13,28,47,14,32)
    for x in (1,25):
        b("brown_terracotta",x,11,32,x+22,14,56)
        b("white_wool",x+1,14,33,x+21,16,55)
        b("yellow_terracotta",x+1,14,32.6,x+21,15,33)
    b("white_wool",4,11,56,44,15,60)

def seating(b, width, depth, textile, height):
    for x in (2,width-5):
        for z in (2,depth-5):
            b(walnut,x,0,z,x+3,4,z+3)
    b(wood,1,3,1,width-1,6,depth-1)
    b(textile,1,5,1,width-1,9,depth-1)
    b(textile,1,6,depth-7,width-1,height,depth-1)
    for x in (1,width-5):
        b(textile,x,7,2,x+4,15,depth-4)
    for x in range(5,width-5,14):
        end=min(x+13.5,width-5)
        if end>x:
            b("white_wool",x,8,2,end,10,depth-7)
            b(textile,x,10,depth-9,end,height-1,depth-6)
    b("yellow_terracotta",6,10,depth-12,13,17,depth-8)
    b("cyan_terracotta",width-13,10,depth-12,width-6,17,depth-8)

def public_range(pool):
    # All geometry is defined here. No library downloads or local game data.
    for alias,name,width,tone in [
            ("sofa","Copper linen sofa",3,"orange_terracotta"),
            ("settee","Hemlock settle",4,"green_terracotta"),
            ("armchair","Harbor reading chair",2,"cyan_terracotta")]:
        d=Design(pool,alias,name,(width,2,2),"living")
        seating(d.box,width*16,32,tone,23)
        for x in ([16] if width==2 else [width*8-9,width*8+9]):
            d.seat(x,10,13)
    for alias,name,h,finish,cloth in [
            ("chair","Elm cafe chair",16,oak,"gray_wool"),
            ("cloud","Ivory cushion chair",21,wood,"white_wool"),
            ("reed","Reed dining chair",24,walnut,"yellow_terracotta"),
            ("willow","Celadon backrest",22,oak,"cyan_terracotta")]:
        d=Design(pool,alias,name,(1,1 if h==16 else 2,1),"dining")
        b=d.box
        for x in (1,13):
            for z in (1,13):b(finish,x,0,z,x+2,h if z==13 else 8,z+2)
        b(finish,1,7,1,15,9,15)
        b(cloth,1.5,9,1,14.5,10,13)
        b(finish,1,h-2,12.5,15,h,15)
        if alias=="reed":
            for x in (4,7,10): b(oak,x,10,13,x+1,h-2,14)
        else:
            b(cloth,3,11,12.5,13,h-2,14.5)
        d.seat(8,10,7)
    b=Design(pool,"table","Trestle writing table",(2,1,1),"study").box
    for x in (3,26):
        b(walnut,x,0,1,x+3,2,15)
        b(wood,x,2,5,x+3,14,11)
        b(brass,x,4,4.75,x+3,5,5)
    b(wood,4,3,7,28,5,9)
    b(walnut,1,12,2,31,14,14)
    b(oak,0,14,0,32,16,16)
    # A single mattress and one wide pillow. Its left half supports a
    # native companion at local [0,1,2], independently of the cabinet side.
    b=Design(pool,"single_bed","Oatmeal single bed with flax throw",(2,1,4),"bedroom").box
    for x in (2,26):
        for z in (2,58):b(walnut,x,0,z,x+4,4,z+4)
    b(wood,1,3,1,31,7,63)
    b(oak,1,7,60,31,16,63)
    b("white_wool",1.5,7,2,30.5,11,60)
    b("white_wool",1,11,1,31,13,32)
    for x in (1,29):b("white_wool",x,6,1,x+2,11,32)
    b("brown_terracotta",1,12,5,31,13.6,18)
    for z in (6,8,15,17):b(ivory,1,13.6,z,31,13.8,z+.55)
    b("white_wool",2,11,32,30,16,55)
    b("yellow_terracotta",2,14,32,30,15,32.5)
    b("white_wool",4,11,55,28,14,60)

    # These three nightstands are independent pieces. Their small
    # accessories are part of the native mesh, with no added emission.
    b=Design(pool,"nightstand_opal","Oak nightstand with opal globe",(1,2,1),"bedroom").box
    for x in (2,12):
        for z in (2,12): b(wood,x,0,z,x+2,6,z+2)
    b(oak,1,4,1,15,13,15)
    b(sage,1.5,5,.6,14.5,12,1.4)
    b(brass,7,8,0,9,9.5,1)
    b(wood,.5,13,.5,15.5,15,15.5)
    b(sage,5,15,6,11,18,12)
    b(brass,6,18,7,10,19,11)
    for y,w,h in ((19,3,1),(20,4,5),(25,3,1),(26,2,.5)):
        b("white_wool",8-w,y,9-w,8+w,y+h,9+w)

    b=Design(pool,"nightstand_books","Open bedside drawer with books and a cup",(1,2,1),"bedroom").box
    for x in (1,13): b(wood,x,0,1,x+2,14,15)
    b(wood,2,1,1,14,3,15)
    volumes(b,3.5,3,4,2)
    b(oak,.5,13,.5,15.5,15,15.5)
    b(kiln,2,15,4,9,16,13)
    b(ivory,2.3,16,4.2,9,17,12.8)
    b(sage,2,17,4,9,17.5,13)
    b(ivory,10,15,6,13,18,9)
    b(walnut,10.4,18,6.4,12.6,18.1,8.6)
    b(ivory,13,16,6.8,14.3,17.6,8.2)

    b=Design(pool,"nightstand","Maple bedside cabinet",(1,2,1),"bedroom").box
    b(walnut,2,0,2,14,3,14)
    b(wood,1,3,1,15,14,15)
    for y in (3,8.5):
        b(oak,1.5,y+.2,.5,14.5,y+5,1.5)
        b(brass,6,y+2,0,10,y+3,.6)
    b(ivory,.5,14,.5,15.5,16,15.5)
    b(brass,5,16,6,11,17,12)
    b(brass,7.5,17,8,8.5,23,9)
    b("white_wool",3.5,22,4,12.5,28,13)
    b=Design(pool,"display","Tea and pottery tower",(1,2,1),"storage").box
    for x in (1,14):b(walnut,x,0,2,x+1,32,15)
    for y in (0,10,20,30):b(wood,1,y,2,15,y+1.5,15)
    volumes(b,2,1.5,4,1)
    for x in (3,9):
        b(ivory,x,11.5,5,x+4,16,10)
        b("cyan_terracotta",x+1,16,6,x+3,18,9)
    flowers(b,8,21.5,8,.7)
    b=Design(pool,"bed","Meadow quilt double bed",(3,2,4),"bedroom").box
    for x in (2,42):
        for z in (2,58):b(walnut,x,0,z,x+4,5,z+4)
    b(wood,1,4,1,47,9,63)
    b(ivory,2,9,2,46,15,61)
    b(oak,1,8,59,47,27,63)
    b(walnut,1,26,58,47,28,64)
    for x in (4,25):
        b("white_wool",x,15,46,x+19,19,58)
        b("light_gray_wool",x+2,19,50,x+17,19.5,55)
    b("green_terracotta",1,14,1,47,16,44)
    b("lime_terracotta",1,16,37,47,17,44)
    for z in (7,11,32):b(ivory,1,16,z,47,16.3,z+1)
    b=Design(pool,"tv","Walnut media console",(3,3,1),"living").box
    for x in (3,41):b(walnut,x,0,2,x+4,3,14)
    b(wood,0,3,0,48,13,16)
    for x in (1,17,33):
        b(oak,x,4,0,x+14,11,1)
        b(brass,x+5,7,0,x+9,8,1.5)
    b(walnut,0,12,0,48,14,16)
    b(ink,15,14,5,33,15,13)
    b(ink,22,15,8,26,18,11)
    b(ink,2,17,7,46,43,10)
    b("gray_concrete",3,18,6.6,45,42,7)
    b("cyan_terracotta",4,19,6.5,44,41,6.6)
    b("light_gray_concrete",7,35,6.25,23,36,6.5)
    b("white_concrete",7,33,6.25,16,34,6.5)
    for x,h in enumerate((3,4,7,9,8,5,3,2,5,6)):
        b("green_terracotta",4+x*4,19,6,8+x*4,19+h,6.5)


def additions(pool):
    # All fronts face -Z. Each hinge, rim and handle remains inside the model bounds.
    blue="cyan_terracotta"
    mint="lime_terracotta"
    cream="white_terracotta"
    cloth="white_wool"
    for key,title,m,w in [("fridge","Buttercream refrigerator",ivory,1),
                          ("icebox","Sage bottom freezer",sage,1),
                          ("french_fridge","French door refrigerator",iron,2)]:
        b=Design(pool,key,title,(w,2,1),"kitchen").box
        width=16*w
        b(ink,1,0,3,width-1,2,15)
        b(m,0,2,3,width,31,16)
        b(ink,.3,2,2.5,width-.3,30.8,3)
        split=22 if key=="fridge" else 11
        for low,high in [(2,split-.3),(split+.3,31)]:
            for x in range(0,width,16):
                b(m,x+.2,low,1,x+15.8,high,2.6)
                handle=x+(13 if x==0 else 2)
                b(brass if w==1 else iron,handle,low+1,0,handle+1,min(low+7,high-1),1)
        b(iron,2,27,.6,6,28,1)
        if key=="icebox":
            b(cream,5,18,.7,10,25,1)
            b("red_terracotta",7,24,.4,8,25.5,.8)
        if w==2:
            b(ink,4,14,.7,10,21,1)
            b(blue,5,15,.4,9,19,.8)
        for x in range(2,width-2,2):b(iron,x,.5,2,x+1,1.5,3)
    b=Design(pool,"enamel_range","Enamel baking range",(1,1,1),"kitchen").box
    b(ink,1,0,3,15,2,15)
    b(ivory,0,2,2,16,15,16)
    b(ink,2,3,1.5,14,10,2)
    b(blue,3,4,1.4,13,8,1.5)
    b(brass,2,10,0,14,11,2)
    for x in (2,6,10,13): b(ink,x,12,1,x+1,13,2)
    for x in (1,9):
        for z in (3,10):
            b(ink,x,15,z,x+5,16,z+5)
            b(iron,x+1,15.8,z+1,x+4,16,z+4)
    b=Design(pool,"basin","Brass bowl vanity",(1,1,1),"bathroom").box
    b(walnut,2,0,4,14,2,15)
    b(oak,1,2,2,15,11,16)
    b(brass,6,7,1,10,8,2)
    b(ivory,0,11,1,16,12,16)
    b(stone,2,12,2,14,13,12)
    for x in (2,13):b(stone,x,13,2,x+1,15,12)
    for z in (2,11):b(stone,3,13,z,13,15,z+1)
    b(brass,7,12,13,9,16,15)
    b(brass,7,15,10,9,16,14)
    b=Design(pool,"compact_wc","Low cistern",(1,1,1),"bathroom").box
    b(stone,4,0,4,12,6,15)
    b(stone,2,6,1,14,9,14)
    b(oak,2,9,1,14,10,12)
    b(ivory,2,5,12,14,15,16)
    b(brass,6,15,13,10,16,15)
    for key,title,w,m in [("alcove_shower","Hand shower niche",1,brass),("rain_shower","Graphite rain screen",2,ink)]:
        b=Design(pool,key,title,(w,3,1),"bathroom").box
        t=16*w
        b(stone,0,0,0,t,2,16)
        b(blue,0,2,14,t,42,16)
        for y in range(3,42,6):b(ivory,0,y,13.6,t,y+.35,14)
        b(m,7,14,12,9,39,13.6)
        b(m,5,16,11,11,18,13)
        b(m,7,38,7,9,40,13)
        b(iron,4,37,4,12,38,11)
        b(m,2,2,5,4,2.4,8)
        if w==2:
            for x in (16,30):b(m,x,2,1,x+2,42,3)
            for y in (2,40):b(m,16,y,1,t,y+2,3)
            for y in (10,22,34):b(m,18,y,1.5,30,y+.6,2.5)
            b(oak,18,22,9,28,23,14)
            for x,c in [(20,ivory),(24,sage)]:b(c,x,23,10,x+2,28,13)
    for key,title,w,m in [("bath_tub","Rolled edge bath",2,stone),("cedar_tub","Cedar soaking bath",1,oak)]:
        b=Design(pool,key,title,(w,1,1),"bathroom").box
        t=16*w
        b(walnut,2,0,2,t-2,3,14)
        b(m,1,3,1,t-1,6,15)
        for x in (0,t-2):b(m,x,5,0,x+2,13,16)
        for z in (0,14):b(m,2,5,z,t-2,13,z+2)
        b("light_blue_terracotta",2,6,2,t-2,10,14)
        b(brass,1,13,6,3,16,10)
        b(brass,3,15,7,6,16,9)
        if w==1:
            for y in (6,11):b(iron,1,y,0,15,y+1,.4)
        else:
            b(oak,21,13,0,27,14,16)
            b(cloth,22,14,3,26,16,10)
    for key,title,m in [("cane_cabinet","Woven cupboard",oak),("blue_drawers","Teal file drawers",blue)]:
        b=Design(pool,key,title,(2,1,1),"storage").box
        for x in (2,28):b(walnut,x,0,3,x+2,4,14)
        b(wood,0,4,2,32,15,16)
        for x in (1,17):
            if m==oak:
                for j in range(0,14,2): b(oak,x+j,5,1,x+j+1.5,14,2)
                for y in (6,10): b(ivory,x,y,.8,x+14,y+.5,1)
            else:
                for y in (5,10):
                    b(m,x,y,1,x+14,y+4.5,2)
                    b(brass,x+4,y+2,0,x+10,y+3,1)
        b(oak,0,15,0,32,16,16)
    b=Design(pool,"ladder_books","Leaning folios",(2,2,1),"office").box
    for x in (0,30):b(walnut,x,0,6,x+2,32,14)
    for y in (1,12,23):
        b(oak,1,y,3,31,y+1,15)
        if y<23:
            volumes(b,3,y+1,5,5)
            volumes(b,18,y+1,6,4)
        else:flowers(b,8,24,8,.6)
    b=Design(pool,"louvre_wardrobe","Louvred armoire",(2,2,1),"bedroom").box
    b(wood,1,0,2,31,31,16)
    for x in (2,17):
        for y in range(3,29,2):b(oak,x,y,1,x+13,y+1.6,2)
    for x in (13,18):b(brass,x,13,0,x+1,18,1)
    b(walnut,0,31,0,32,32,16)
    trims(pool)
    props(pool)

def trims(pool):
    for key,name,m in [("curtain","Tieback linen","orange_terracotta"),
                       ("gingham_curtain","Checked valance","red_terracotta"),
                       ("voile_curtain","Pearl drape","light_gray_wool")]:
        b=Design(pool,key,name,(1,2,1),"curtains","wall").box
        b(brass,0,30,9,16,31,11)
        for i,x in enumerate(range(2,14,2)):
            z=10+i%2
            c=m if i%2 else "white_wool"
            b(c,x,16,z,x+2,30,14)
            b(c,x,1,z-1,x+2,13,14)
            b(brass,x,29,9,x+1,32,10)
            if key=="gingham_curtain":
                for y in (2,6,10,18,22,26):b("pink_terracotta",x,y,z-1.3,x+2,y+2,z+.1)
        b(m,4,13,11,12,16,15)
        b(brass,4,14,9,12,15,11)
    # Parked sliding panels use an opaque side wall. The opening's moving
    # vanilla leaf and both approach cells always belong to SVoxel.
    for key,name in [("oak_door","Parked oak barn door"),("lattice_door","Parked lattice sliding door")]:
        b=Design(pool,key,name,(1,2,1),"door","wall").box
        b(ink,0,30,10,16,31,16)
        for x in (1,12):b(wood,x,0,11,x+3,30,15)
        for y in (0,12,27):b(walnut,2,y,10,14,y+3,15)
        if key=="oak_door":
            for x in (4,6,8,10):b(oak,x,2,12,x+1.8,28,15)
            for x in (2,12):b(iron,x,28,9,x+2,32,11)
        else:
            b(ivory,4,3,14,12,27,15)
            for x in (6,9):b(oak,x,3,11,x+1,27,14)
            for y in (7,18,22):b(oak,4,y,11,12,y+1,14)
        b(brass,12,10,9,13,16,11)
    for key,name in [("robe_hooks","Hanging robes"),("tea_towels","Tea towels and pan"),("key_board","Welcome key rack")]:
        b=Design(pool,key,name,(1,1,1),"decor","wall").box
        b(wood,1,12,12,15,15,16)
        for x,m in [(2,sage),(9,ivory)]:
            b(brass,x+1,10,9,x+3,14,12)
            if key=="key_board":
                b(iron,x+1,6,10,x+2,10,11)
                b(brass,x+2,6,10,x+4,8,11)
            elif key=="tea_towels" and x==9:
                b(ink,10,5,10,12,11,11)
                b(ink,8,1,9,14,7,11)
            else:
                b(m,x,1,9,x+5,11,12)
                b("orange_terracotta",x,2,8,x+5,3,9)
    for key,name in [("art_print","Herbarium"),("pin_board","Notice board")]:
        b=Design(pool,key,name,(1,1,1),"decor","wall").box
        b(walnut,1,1,13,15,15,16)
        b(ivory if key=="art_print" else oak,2,2,12,14,14,13)
        if key=="art_print":
            b(sage,7,3,11,8,12,12)
            for x,y in ((4,5),(8,7),(4,9)):b("moss_block",x,y,11,x+3,y+2,12)
        else:
            for x,y,c in ((3,5,ivory),(8,4,"white_wool"),(8,9,sage)):
                b(c,x,y,11,x+4,y+4,12)
                b(brass,x+1,y+3,10,x+2,y+4,11)
    for key,name in [("towel_shelf","Bath linen shelf"),("spice_wall","Herb rack")]:
        b=Design(pool,key,name,(1,1,1),"decor","wall").box
        b(oak,0,2,6,16,4,16)
        if key=="towel_shelf":
            for i,c in enumerate((ivory,sage,ivory)):b(c,2+i,4+i*3,7,14-i,7+i*3,15)
        else:
            flowers(b,5,4,10,.85)
            for x,c in [(9,kiln),(12,ivory)]:
                b(c,x,4,9,x+2,9,12)
                b(brass,x,9,9,x+2,10,12)

def props(pool):
    for key,name in [("kettle","Teapot with enamel mug"),("spice_jars","Apothecary jars"),("soap_set","Pump and porcelain dish"),
                     ("linen_rolls","Rolled washcloths"),("terrarium","Moss garden"),("camera","Camera on an album"),
                     ("mail_tray","Sealed letters"),("chess","Inlaid chess set"),("water_set","Carafe and cups")]:
        b=Design(pool,key,name,(1,1,1),"decor","tabletop").box
        if key=="kettle":
            b(sage,4,0,4,11,6,11)
            b(brass,5,6,5,10,7,10)
            b(wood,7,7,7,9,8,9)
            b(sage,1,4,6,4,6,8)
            b(ivory,11,0,7,15,4,11)
            b(walnut,12,3.9,8,14,4,10)
        elif key in ("spice_jars","water_set"):
            b(oak,1,0,4,15,1,12)
            for i,(x,h) in enumerate([(2,6),(6,10),(10,7)]):
                c=[kiln,sage,ivory][i] if key=="spice_jars" else (iron if i==1 else ivory)
                b(c,x,1,6,x+3,h,10)
                b(brass,x,h,6,x+3,h+1,10)
        elif key=="soap_set":
            b(sage,4,0,6,7,6,10)
            b(brass,5,6,7,6,8,9)
            b(ink,4,8,7,7,9,9)
            b(ivory,8,0,6,13,1,10)
            b("pink_terracotta",9,1,7,12,2,9)
        elif key=="linen_rolls":
            for x,y,c in [(3,0,ivory),(8,0,sage),(6,4,ivory)]:
                b(c,x,y,5,x+4,y+4,11)
                b(wood,x+1,y+1,4.9,x+3,y+3,5)
        elif key=="terrarium":
            b(wood,3,0,4,13,2,12)
            b("moss_block",4,2,5,12,3,11)
            flowers(b,7,3,8,.65)
            b(stone,10,3,7,12,6,10)
        elif key=="camera":
            b(wood,3,0,4,13,2,12)
            b(ink,4,2,6,12,7,11)
            b(iron,5,7,7,9,8,10)
            b(iron,6,3,4,10,6,6)
            b(ink,7,3.5,3,9,5.5,4)
        elif key=="mail_tray":
            b(oak,2,0,4,14,1,12)
            for j in range(3):b(ivory,3+j,1+j,5,11+j,2+j,11)
            b("red_terracotta",8,4,7,10,5,9)
        else:
            b(walnut,3,0,3,13,1,13)
            for i in range(8):
                for j in range(8):
                    if (i+j)%2:b(ivory,4+i,1,4+j,5+i,1.1,5+j)
            for x,z,c in [(5,5,ink),(9,6,ink),(7,9,stone),(10,10,stone)]:
                b(c,x,1,z,x+1,3,z+1)


def foliage_range(pool):
    # Different branch structures and leaf profiles. Soil, crown and supports
    # share contact faces even on the smallest shelves.
    leaf="moss_block"
    shade="green_wool"
    def pot(b,c,h,r):
        b(c,9-r,0,9-r,7+r,h-1,7+r)
        b(c,8-r,h-1,8-r,8+r,h,8+r)
        b("brown_terracotta",8.6-r,h,8.6-r,7.4+r,h+.2,7.4+r)
    def flower(b,x,y,z,c):
        for a,t in ((1,0),(-1,0),(0,1),(0,-1)):
            b(c,x+a-.65,y-.4,z+t-.65,x+a+.65,y+.8,z+t+.65)
        b("yellow_terracotta",x-.55,y,z-.55,x+.55,y+1.1,z+.55)
    def blades(b,y,h):
        for j,(x,z) in enumerate(((1,0),(-1,0),(0,-1),(0,1),(1,-1),(-1,1),(-1,-1),(1,1))):
            for i in range(3):
                a=8+x*(i+1)*1.8
                t=8+z*(i+1)*1.8
                base=y+i*h/3
                b([shade,sage,leaf][(j+i)%3],a-1.3,base,t-1.3,a+1.3,base+h/3+.1,t+1.3)
    b=Design(pool,"rubber_tree","Branched rubber tree in a ribbed pot",(1,2,1),"living").box
    pot(b,ivory,8,5)
    for x in (4,6,8,10):b(kiln,x,1,3.75,x+.55,7,4)
    b(wood,7,8,7,9,29,9)
    for j,(x,z,y) in enumerate([(1,6,12),(8,9,15),(5,1,18),(2,9,21),(9,5,24),(4,5,28)]):
        b(wood,min(x+2,7),y, min(z+2,7),max(x+3,9),y+.7,max(z+3,9))
        b([shade,sage,leaf][j%3],x,y,z,x+5,y+2,z+5)
        b(leaf,x+1,y+2,z+1,x+4,y+2.5,z+4)
    b=Design(pool,"fan_palm","Rattan fan palm",(1,2,1),"living").box
    pot(b,oak,7,5)
    for y in (2,4,6):b(wood,3.8,y,3.8,12.2,y+.7,12.2)
    b(wood,7,7,7,9,22,9)
    blades(b,12,8)
    blades(b,20,7)
    b=Design(pool,"sansevieria","Striped snake plant",(1,2,1),"living").box
    pot(b,kiln,7,5)
    for i,(x,z,y) in enumerate([(5,6,16),(8,8,22),(10,5,19),(6,9,18),(10,9,14)]):
        b([leaf,shade,sage][i%3],x,7,z,x+1.8,y,z+1.4)
        b(sage,x+.4,y,z+.25,x+1.5,y+2,z+1)
        b(leaf,x,8,z-.1,x+.35,y,z+.1)
    b=Design(pool,"tiered_fern","Fern on a two-tier wood stand",(1,2,1),"living").box
    for x in (2,12):
        for z in (2,12):b(wood,x,0,z,x+1.6,13,z+1.6)
    for y in (2,12):b(oak,1,y,1,15,y+1,15)
    b(wood,4,3,6,12,5,11)
    b(ivory,4,5,6,11,6,10)
    b(ivory,4,13,4,12,17,12)
    blades(b,17,4)
    b=Design(pool,"bud_vase","Three meadow stems in glazed ceramic",(1,1,1),"living","tabletop").box
    pot(b,ivory,4,3)
    b(ivory,6.6,4,6.6,9.4,6,9.4)
    for x,y,z in ((5.5,10,8),(8,14,7),(10.5,11.5,9)):
        b(shade,min(x,7.8),6,min(z,7.8),max(x+.35,8.2),6.5,max(z+.35,8.2))
        b(shade,x,6,z,x+.35,y,z+.35)
        b(leaf,x-1.2,8,z-.3,x+.2,8.8,z+.8)
        flower(b,x,y,z,ivory if y<12 else "pink_wool")
    b=Design(pool,"table_bonsai","Asymmetric miniature pine",(1,1,1),"living","tabletop").box
    b(kiln,2,0,5,14,2,11)
    b(leaf,2.5,2,5.5,13.5,2.6,10.5)
    b(wood,7,2.5,7,9,7,9)
    b(wood,4,5,7,11,6,8)
    b(wood,5,6,7,6,10,8)
    b(shade,8,6,5,14,8,10)
    b(leaf,2,9,6,9,11,10)
    b(sage,4,11,7,7,12,9)
    b=Design(pool,"bloom_dish","Low bowl with daisy rosettes",(1,1,1),"living","tabletop").box
    pot(b,kiln,3,5)
    for x,z in ((5,6),(11,7),(8,10)):
        b(leaf,x-1.5,3,z-1.5,x+1.5,4.2,z+1.5)
        flower(b,x,4.5,z,ivory)
    for key,name,c in (("pearl_vine","Hanging string of pearls",ivory),
                       ("fern_basket","Slatted fern basket",oak),
                       ("flower_hanger","Trailing flowering basket",kiln)):
        b=Design(pool,key,name,(1,1,1),"living","ceiling").box
        b(wood,6,15,6,10,16,10)
        for x in (5,10):
            b(brass,x,10,7,x+.5,14,8)
            b(brass,min(7,x),14,7,max(9,x+.5),15,8)
        b(c,4,7,4,12,10,12)
        b(c,3,9,3,13,10,13)
        b(leaf,4,10,4,12,11,12)
        if key=="fern_basket":
            blades(b,10,3)
            for x in (4,6,8,10):b(wood,x,7,3.8,x+.6,9,4)
        else:
            for j,(x,z,end) in enumerate([(3,4,2),(6,3,5),(11,3,1),(13,7,4),(8,13,3)]):
                b(shade,x-.2,end,z-.2,x+.2,10,z+.2)
                for y in range(end,11,2):
                    b([shade,sage,leaf][(y+j)%3],x-.9,y,z-.9,x+.9,y+1.4,z+.9)
                if key=="flower_hanger":flower(b,x,end,z,ivory if j%2 else "pink_wool")


def meals(pool):
    # Keep clear rims: each half of a table has its own nonoverlapping setting.
    for key,name in (("rice_setting","Glazed rice bowl with chopsticks"),
                     ("toast_setting","Check napkin, toast and berry jam"),
                     ("supper_plate","Porcelain plate with greens and cutlery")):
        b=Design(pool,key,name,(1,1,1),"kitchen","tabletop").box
        b(ivory,1.5,0,3,14.5,.3,13)
        for x in (2,13): b(sage,x,.3,3,x+.5,.43,13)
        if key=="rice_setting":
            b(wood,5,.31,5,10,1,10)
            b(stone,4,1,4,11,3.5,11)
            b(sage,3.6,3,3.6,11.4,4,11.4)
            b(stone,4.25,4,4.25,10.8,4.8,10.8)
            b("moss_block",6,4.8,6,8,5.4,8)
            for z in (11.7,12.4):b(walnut,3,.3,z,13,.65,z+.35)
        elif key=="toast_setting":
            b(stone,3,.3,4,10,.85,11)
            for y in (.85,1.7):
                b(wood,3.5,y,5,9.5,y+.85,10)
                b(oak,4,y+.7,5.5,9,y+1,9.5)
            b("red_terracotta",5,2.7,6,8,3,9)
            b(kiln,10.5,.3,4,13.5,3.4,7)
            b(ivory,10.3,3.4,3.8,13.7,4.1,7.2)
        else:
            b(stone,4,.3,4,12,.8,12)
            b(stone,3.5,.8,4.5,12.5,1,11.5)
            for x,z,c in [(5,5,"moss_block"),(6,8,sage),(9,7,"red_terracotta"),(8,5,oak)]:
                b(c,x,1,z,x+2,2.4,z+2)
            for x in (2.7,13):b(iron,x,.45,4,x+.55,.8,11)
            b(iron,12.6,.8,8,13.9,1,11)
    b=Design(pool,"tea_duo","Footed cake stand and striped tea cup",(1,1,1),"kitchen","tabletop").box
    b(ivory,3,0,6,9,1,11)
    b(brass,5,1,7,7,4,9)
    b(ivory,2,4,5,10,5,12)
    b(wood,3,5,6,9,7,11)
    b(ivory,3,7,6,9,8,11)
    b("red_terracotta",5,8,7,7,9.5,9)
    b(stone,9,0,3,14,1,8)
    b(sage,10,1,4,13,5,7)
    b(walnut,10.3,5,4.3,12.7,5.1,6.7)
    b(ivory,13,2,5,14.3,4,6)
    b=Design(pool,"chop_board","Cut greens, carrot and paring knife",(1,1,1),"kitchen","tabletop").box
    b(oak,1,0,3,15,1.3,13)
    for x in (3,5,7):
        b("orange_terracotta",x,1.3,6,x+1.45,2.6,9)
    for z in (5,7,9):
        b("moss_block",9,1.3,z,13,3.2,z+1.6)
    b(wood,2,1.3,10,6,2.4,11)
    b(iron,6,1.3,10,11,1.8,12)
    b=Design(pool,"baking_set","Dough, flour and rolling pin",(1,1,1),"kitchen","tabletop").box
    b(wood,1,0,3,15,1,13)
    for x in (3,7,11):
        b(ivory,x,1,5,x+3,3,8)
        b(stone,x+.5,3,6,x+2,3.4,7)
    b(walnut,1,1.8,10,15,2.5,11)
    b(oak,3,1,9,13,3.6,12)
    b=Design(pool,"utensil_pot","Spoon crock, spatula and oil cruet",(1,1,1),"kitchen","tabletop").box
    b(stone,3,0,6,9,6,11)
    b(sage,3,4,5.8,9,5,6)
    for x,h,c in ((4,11,wood),(6,13,iron),(8,10,oak)):
        b(c,x-.35,6,8,x+.35,h,9)
        b(c,x-1,h-2,7.5,x+1,h+.5,9)
    b(sage,10,0,4,13,6,8)
    b(sage,10.6,6,5,12.4,8,7)
    b(wood,10.5,8,4.9,12.5,9,7.1)
    # Wall rail and upper shelf over the worktop.
    b=Design(pool,"mug_rail","Mugs under a jar shelf",(2,1,1),"kitchen","wall").box
    b(walnut,1,8,9,31,9,16)
    for i,x in enumerate((3,10,17,24)):
        b(brass,x+2,6,12,x+3,8,13)
        b([ivory,sage,kiln,stone][i],x,2,11,x+4,6.3,15)
        b(oak,x+4,3,12,x+5.5,5.5,13)
        b([wood,ivory,kiln,sage][i],x,9,11,x+4,13+i%2,15)
        b(walnut,x-.25,13+i%2,10.75,x+4.25,13.8+i%2,15.25)

def stepped_storage(pool):
    for key,name in (("ceramic_tower","Open crockery hutch"),("reading_tower","Books, letters and a picture niche")):
        b=Design(pool,key,name,(1,3,1),"storage").box
        h=39 if key=="ceramic_tower" else 46
        b(wood,1,0,14,15,h,16)
        for x in (1,13): b(oak,x,0,3,x+2,h,15)
        for y in (0,10,23,h-2):b(walnut,0,y,2,16,y+2,16)
        b(oak,3,2,4,13,10,14)
        b(brass,7,7,3,9,8,4)
        if key=="ceramic_tower":
            for y in (12,13.4,14.8,16.2):
                b(stone,4,y,5,12,y+1.1,13)
            b(sage,5,25,6,11,31,12)
            b(sage,6,31,7,10,34,11)
            b(ivory,4,29,5,12,30,13)
        else:
            volumes(b,3,12,6,3)
            b(walnut,4,25,10,12,33,12)
            b(ivory,5,26,9.8,11,32,10)
            b(sage,6,26,9.6,10,29,9.8)
            b(oak,3,34,2,13,35,15)
            b(ivory,4,35,6,11,38,13)
            b(wood,5,38,6,12,40,12)
    for key,name in (("market_crate","Slatted produce crate"),("floor_basket","Reed basket with a folded quilt")):
        b=Design(pool,key,name,(1,1,1),"storage").box
        b(wood,1,0,1,15,1.5,15)
        for x in (1,13):
            for z in (1,13):b(wood,x,1,z,x+2,8,z+2)
        for y in (1.5,4,6.5):
            for a in (1,14):
                b(oak,a,y,1,a+1,y+1.75,15)
                b(oak,1,y,a,15,y+1.75,a+1)
        if key=="market_crate":
            for x in (3,7,11):
                for z in (3,7,11):
                    b([sage,kiln,"moss_block"][(x+z)%3],x,1.5,z,x+2.7,9+(x+z)%2,z+2.7)
                    b(wood,x+1,9,z+1,x+1.5,10,z+1.5)
        else:
            b(ivory,3,1.5,3,13,9,13)
            b(sage,4,9,3,12,11,13)
            b(ivory,4,9,5,12,11.2,6)
    for key,name in (("serving_cart","Tea trolley with stacked cups"),("record_rack","Stepped magazine and record stand")):
        b=Design(pool,key,name,(1,2,1),"storage").box
        for x in (1,13):
            for z in (2,12):b(walnut,x,0,z,x+2,16,z+2)
        for y in (2,13): b(oak,1,y,2,15,y+1.5,14)
        volumes(b,3,3.5,5,3)
        if key=="serving_cart":
            for x in (3,9):
                for y in (14.5,17):
                    b(ivory,x,y,6,x+4,y+2.5,11)
                    b(sage,x+4,y+.6,7,x+5,y+2,9)
            b(brass,1,15,11,2,21,13)
            b(brass,14,15,11,15,21,13)
            b(wood,1,21,11,15,22,13)
        else:
            for i,c in enumerate((kiln,sage,ivory)):
                b(c,3+i,14.5,5+i*3,11+i,20+i*3,6+i*3)
                b(ink,4+i,18+i*3,4.8+i*3,9+i,19+i*3,5+i*3)


def curios(pool):
    # Non-emitting decorative features: a mantel is a still life, not a fire block.
    b=Design(pool,"hearth","Carved stone mantel with copper grate",(2,2,1),"living").box
    b(wood,0,0,2,32,2,16)
    b(ink,3,2,13,29,20,16)
    b("polished_andesite",3,2,3,29,4,15)
    for x in (1,25):
        b(ivory,x,2,4,x+6,21,16)
        for y in (2,17): b(stone,x-1,y,3,x+7,y+2,16)
        for off in (1,3): b(stone,x+off,4,3.6,x+off+1,17,4)
    b(ivory,6,18,4,26,21,16)
    b(walnut,0,21,2,32,23,16)
    for x,h in ((9,11),(12,13),(15,16),(18,12),(21,14)):
        b("orange_concrete",x,5,10,x+2.4,h,12)
        b("yellow_concrete",x+.6,5,9.9,x+2,h-2,10)
    b(wood,8,4,7,24,7,10)
    for x in range(8,25,3): b(ink,x,4,4,x+.7,9,5)
    b(ink,7,8,4,25,9,5)
    b(walnut,4,23,10,14,31,12)
    b(ivory,5,24,9.8,13,30,10)
    b(sage,5,24,9.5,11,27,9.8)
    for x,h in ((20,28),(24,30),(27,26)):
        b(ivory,x,23,6,x+2,h,8)
        b(ink,x+.8,h,7,x+1.2,h+.7,7.3)
    b=Design(pool,"aquarium","Planted aquarium with a pair of fish",(2,2,1),"living").box
    b(wood,1,0,2,31,11,16)
    for x in (2,16):
        b(oak,x,1,1,x+13,10,2)
        b(brass,x+6,7,.4,x+8,8,1)
    for y in (11,29): b(walnut,0,y,1,32,y+2,16)
    for x in (1,30):
        b(ink,x,13,2,x+1,29,15)
        b("light_blue_stained_glass",x,13,3,x+1,29,14)
    b("dark_prismarine",2,13,14,30,29,16)
    b("prismarine",2,23,13.8,30,29,14)
    b(ivory,2,13,3,30,14,14)
    for x,h in ((3,24),(6,19),(23,21),(26,26),(28,20)):
        b("green_wool",x,14,9,x+1,h,10)
        for y in range(15,h,3):
            b("moss_block",x-1,y,8,x+2,y+1.5,10)
    for x,y,c,flip in [(8,22,"orange_concrete",False),(17,17,stone,True)]:
        b(c,x,y,5,x+5.5,y+3,7)
        b(c,x+1.5,y+2,5,x+4,y+4,7)
        t=x-2 if flip else x+5.5
        b(c,t,y-.5,5.5,t+2,y+3.5,6.5)
        u=x+4 if flip else x+.6
        b(ink,u,y+1.5,4.8,u+.8,y+2.3,5.1)
    for x,y in ((11,27),(10,25),(24,22),(23,24),(24,27)):
        b("light_blue_stained_glass",x,y,4,x+.65,y+.65,5)
    for key,wall in (("guitar_stand",False),("wall_lute",True)):
        b=Design(pool,key,"Peg-mounted lute" if wall else "Acoustic guitar on a stand",
                 (1,1,1) if wall else (1,2,1),"music","wall" if wall else "floor").box
        if wall:
            b(wood,3,9,14,13,11,16)
            b(brass,6,9.5,11,10,10.4,15)
        else:
            b(walnut,1,0,2,15,1.5,15)
            b(wood,7,1,11,9,20,13)
            b(ink,5,18,8,11,19,12)
            b(ink,4,1,4,12,3,11)
        def note(c,x,y,z,w,h):
            scale=1 if wall else 1.85
            b(c,8+(x-8)*scale,(y+(0 if wall else 1))*scale,z+(5 if wall else 0),
              8+(x+w-8)*scale,(y+h+(0 if wall else 1))*scale,z+(5 if wall else 0)+(.22 if z<5 else 2))
        note(oak,5,0,5,6,4)
        note(oak,6,4,5,4,1)
        note(oak,5.5,5,5,5,2)
        note(walnut,7.4,6,6,1.2,7)
        note(wood,7,13,6,2,2)
        note(ink,7,4,4.8,2,2)
        note(walnut,6.5,1,4.8,3,.65)
        for x in (7.65,8.25): note(ivory,x,1.5,4.7,.1,12)
        for y in (13,14):note(brass,6.6,y,5.9,2.8,.3)
    b=Design(pool,"turntable","Turntable and record sleeve",(1,1,1),"music","tabletop").box
    b(wood,2,0,3,14,2.5,13)
    b(oak,3,2,11,13,11,13)
    b(kiln,4,3,10.75,12,10,11)
    b(ivory,5,5,10.6,10,6,10.8)
    b(ink,3,2.5,4,10,3,10)
    b(ink,4,2.5,3,9,3,11)
    b("red_terracotta",5.5,3,6,7.5,3.3,8)
    b(brass,11,2.5,5,12,4,10)
    b(iron,8,3.5,5,12,4,6)
    b=Design(pool,"table_radio","Bakelite radio with tuning dial",(1,1,1),"music","tabletop").box
    b(wood,2,0,5,14,7,11)
    b(ink,3,1,4.6,10,6,5)
    for x in (4,6,8): b(oak,x,1,4.2,x+.5,6,4.6)
    for y in (1,4): b(brass,11,y,4,13,y+1.6,5)
    b(iron,12,7,9,12.4,13,9.5)
    def ball(b,x,y,z):
        for dx,dy,dz,w,h,d in [(1,0,1,4,6,4),(0,1,1,6,4,4),(1,1,0,4,4,6)]:
            b(ivory,x+dx,y+dy,z+dz,x+dx+w,y+dy+h,z+dz+d)
        b(kiln,x+.95,y+2,z-.05,x+5.05,y+3,z+6.05)
        b(sage,x+2,y+.95,z-.1,x+3,y+5.05,z+6.1)
    b=Design(pool,"patch_ball","Striped play ball in a wooden ring",(1,1,1),"living","tabletop").box
    b(wood,4,0,4,12,1,12)
    ball(b,5,1,5)
    def cubes(b,x,y,z):
        for i,(u,v,c) in enumerate([(0,0,sage),(3.3,0,ivory),(6.6,0,oak),(1.8,3,kiln),(5,3,sage),(3.4,6,ivory)]):
            b(c,x+u,y+v,z,x+u+3,y+v+3,z+3)
            b(walnut,x+u+1,y+v+1,z-.2,x+u+2,y+v+2,z)
    b=Design(pool,"wood_blocks","Tower of six painted blocks",(1,1,1),"living","tabletop").box
    cubes(b,3,0,7)
    b(oak,8,0,3,11,3,6)
    b=Design(pool,"play_shelf","Toy ledge with a ball and wooden blocks",(2,1,1),"living","wall").box
    b(wood,1,1,7,31,2.5,16)
    cubes(b,5,2.5,9)
    ball(b,18,2.5,8)
    for x in (3,27): b(walnut,x,0,13,x+2,1,16)
    b=Design(pool,"toy_train","Steam engine and toy wagon",(1,1,1),"living","tabletop").box
    for x in (2,9):
        for u in (x,x+3):
            b(ink,u,0,5,u+1.5,2,11)
        b(oak,x,1.5,6,x+5,3,10)
    b(sage,2,3,6,7,5,10)
    b(kiln,9,3,6,14,6,10)
    b(walnut,9,6,5.5,14.5,7,10.5)
    b(brass,3,5,7,4,7,9)
    for key,coat,ear in [("rag_bear",wood,1.6),("felt_bunny",ivory,4.5)]:
        b=Design(pool,key,"Cloth bear in a scarf" if key=="rag_bear" else "Long-eared felt rabbit",
                 (1,1,1),"living","tabletop").box
        b(coat,5,0,6,11,6,11)
        b(coat,4.5,6,4.8,11.5,11,11)
        b(sage,4.8,5.5,5.5,11.2,6.5,11.3)
        for x in (5,9):
            b(coat,x,11,7,x+2,11+ear,9)
            b("pink_wool",x+.4,11,6.8,x+1.6,10.8+ear,7)
            b(ink,x+.7,8,4.5,x+1.4,8.9,4.9)
            b(coat,x-1,0,4,x+2,2.8,7)
        b(stone,6.5,6.7,4,9.5,8.2,5)
        b(walnut,7.5,7.4,3.7,8.5,8.1,4)
    b=Design(pool,"globe","Desk globe with brass meridian",(1,1,1),"study","tabletop").box
    b(walnut,4,0,5,12,1,11)
    b(brass,7,1,7,9,4,9)
    b("prismarine",4,4,5,12,11,11)
    b("prismarine",5,5,4,11,10,12)
    b(sage,5,6,3.8,7,10,4.2)
    b("moss_block",8,5,3.8,11,8,4.2)
    b(brass,12,3,7,13,12,9)
    for y in (3,11):b(brass,7,y,7,12,y+1,9)
    b=Design(pool,"sewing_kit","Spools and scissors in a sewing basket",(1,1,1),"living","tabletop").box
    b(wood,3,0,4,13,4,12)
    for y in (1,3):b(oak,2.8,y,3.8,13.2,y+.5,12.2)
    for x,c in ((4,kiln),(7,sage),(10,ivory)):
        b(c,x,4,6,x+2,7,9)
        b(walnut,x+.5,7,7,x+1.5,7.7,8)
    b(iron,10,4,10,11,10,11)
    b(iron,9,9,10,12,10,11)
    b=Design(pool,"postcard_line","Twine, keepsakes and pinned photographs",(2,1,1),"living","wall").box
    b(wood,1,12,14,31,12.6,16)
    for i,x in enumerate((3,12,21)):
        y=4-i%2
        b(ivory,x,y,13,x+7,12,14)
        b([sage,oak,kiln][i],x+.7,y+1.5,12.9,x+6.3,11,13)
        b(stone,x+1,8,12.8,x+2,9,13)
        b(wood,x+3,11,12.4,x+4,13.4,14.5)

def bake(destination):
    destination=Path(destination)
    destination.mkdir(parents=True,exist_ok=True)
    records={}
    rules=json.loads((Path(__file__).resolve().parents[1]/"src/scenes.json").read_text(encoding="utf-8"))
    for alias,(design,name,tag,layer) in collection().items():
        rule=rules[alias]
        raw=design.payload(name,tag,[rule.get("family",alias),*rule["zones"]])
        digest=sha256(raw).hexdigest()
        (destination/(digest+".nbt")).write_bytes(raw)
        records[alias]=dict(name=name,content=-1,size=design.size,light=0,key=digest,sha256=digest,layer=layer,
                            bounds=[0,0,0]+[v-1 for v in design.size],lift=8,origin="studio")
        # Derive visual height and conservative prop footprint from real elements.
        boxes=[p for p in design.parts if p["Type"]=="element"]
        records[alias]["height_px"]=math.ceil(max(p["To"][1] for p in boxes))
        if layer=="tabletop":
            w,d=(max(p["To"][axis] for p in boxes)-min(p["From"][axis] for p in boxes) for axis in (0,2))
            records[alias]["surface_px2"]=math.ceil(w*d)
        if alias in ("coffee","coffee_compact"):
            records[alias]["table_on_rug"]=True
    return records

if __name__=="__main__":
    import sys
    bake(sys.argv[1])
