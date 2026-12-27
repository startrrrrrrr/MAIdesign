"""Original pixel-scale Immersive Furniture designs. Write the native NBT, not a voxel mock-up."""
import struct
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
    def payload(self,name,tag):
        x,y,z=self.size
        fields=dict(Tags=["maidesign",tag],SizeZ=z,SizeY=y,Dependencies=[],ToggleLight=Byte(0),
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
    b=Design(pool,"coffee","Rounded tea bench",(2,1,1),"living").box
    for x in (2,27):
        for z in (3,10): b(walnut,x,0,z,x+3,8,z+3)
    b(wood,2,2,3,30,3,13)
    b(oak,0,8,2,32,10,14)
    b(oak,1,8,1,31,10,15)
    for x,z in [(7,6),(15,8)]:
        b(ivory,x,10,z,x+4,10.6,z+4)
        b(stone,x+.5,10.6,z+.5,x+3.5,13.4,z+3.5)
        b(walnut,x+.8,13.4,z+.8,x+3.2,13.6,z+3.2)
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
    for alias,name,tone in [("runner","Saffron runner","yellow_terracotta"),("mat","Sage bath mat",sage)]:
        b=Design(pool,alias,name,(2,1,1),"living","rug").box
        b(ivory,0,0,1,32,.4,15)
        b(tone,1,.4,2,31,.6,14)
        for x in (3,28):b(ivory,x,.6,2,x+1,.7,14)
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
    return pool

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


def bake(destination):
    destination=Path(destination)
    destination.mkdir(parents=True,exist_ok=True)
    records={}
    for alias,(design,name,tag,layer) in collection().items():
        raw=design.payload(name,tag)
        digest=sha256(raw).hexdigest()
        (destination/(digest+".nbt")).write_bytes(raw)
        records[alias]=dict(name=name,content=-1,size=design.size,light=0,key=digest,sha256=digest,layer=layer,
                            bounds=[0,0,0]+[v-1 for v in design.size],lift=8,origin="studio")
    return records

if __name__=="__main__":
    import sys
    bake(sys.argv[1])
