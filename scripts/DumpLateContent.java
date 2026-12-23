package net.minecraft.src;
import java.lang.reflect.*;
import java.util.*;
public class Dump {
  static StringBuilder o=new StringBuilder();
  static String q(String s){return s==null?"null":"\""+s.replace("\\","\\\\").replace("\"","\\\"")+"\"";}
  static Object get(Object x,String... names)throws Exception{for(String n:names)for(Class c=x.getClass();c!=null;c=c.getSuperclass())try{Field f=c.getDeclaredField(n);f.setAccessible(true);return f.get(x);}catch(NoSuchFieldException e){}return null;}
  static Object call(Object x,String n,Object... a)throws Exception{for(Class c=x.getClass();c!=null;c=c.getSuperclass())for(Method m:c.getDeclaredMethods())if(m.getName().equals(n)&&m.getParameterTypes().length<=a.length){m.setAccessible(true);return m.invoke(x,Arrays.copyOf(a,m.getParameterTypes().length));}return null;}
  static String stack(ItemStack s)throws Exception{if(s==null)return "null";return "["+s.itemID+","+s.stackSize+","+s.getItemDamage()+"]";}
  public static void main(String[] a)throws Exception{
    String[] want=a[0].split(",");
    o.append("{\"version\":"+q(a[1])+",\n\"blocks\":[\n");
    boolean first=true;
    for(int i=1;i<256;i++){Block b=Block.blocksList[i];if(b==null)continue;
      if(!first)o.append(",\n");first=false;
      o.append("{\"id\":"+i+",\"class\":"+q(b.getClass().getSimpleName())+",\"name\":"+q(b.getBlockName())+",\"hardness\":"+get(b,"blockHardness")+",\"resistance\":"+get(b,"blockResistance")+",\"opaque\":"+b.isOpaqueCube()+",\"normal\":"+b.renderAsNormalBlock()+",\"render\":"+b.getRenderType()+",\"opacity\":"+Block.lightOpacity[i]+",\"light\":"+Block.lightValue[i]+",\"slip\":"+b.slipperiness+",\"ticks\":"+Block.tickOnLoad[i]);
      StepSound s=b.stepSound;o.append(",\"sound\":"+q(s.stepSoundDir2())+",\"volume\":"+s.getVolume()+",\"pitch\":"+s.getPitch());
      Material m=b.blockMaterial;o.append(",\"solid\":"+m.isSolid()+",\"liquid\":"+m.getIsLiquid()+",\"burns\":"+get(m,"canBurn")+",\"push\":"+m.getMaterialMobility());
      o.append(",\"min\":["+b.minX+","+b.minY+","+b.minZ+"],\"max\":["+b.maxX+","+b.maxY+","+b.maxZ+"]");
      o.append(",\"tiles\":[");for(int d=0;d<16;d++){o.append(d>0?",[":"[");for(int f=0;f<6;f++){int t;try{t=b.getBlockTextureFromSideAndMetadata(f,d);}catch(Throwable e){t=-1;}o.append((f>0?",":"")+t);}o.append("]");}o.append("]");
      o.append(",\"drops\":[");for(int d=0;d<16;d++){String r;try{int id=((Number)call(b,"idDropped",d,new Random(1),0)).intValue();int n0=99,n1=0;for(int k=0;k<200;k++){int n=b.quantityDropped(new Random(k*7919L));n0=Math.min(n0,n);n1=Math.max(n1,n);}Method dm=null;for(Class c=b.getClass();c!=null&&dm==null;c=c.getSuperclass())try{dm=c.getDeclaredMethod("damageDropped",int.class);}catch(NoSuchMethodException e){}dm.setAccessible(true);r="["+id+","+n0+","+n1+","+dm.invoke(b,d)+"]";}catch(Throwable e){r="null";}o.append((d>0?",":"")+r);}o.append("]}");}
    o.append("],\n\"items\":[\n");first=true;
    for(int i=1;i<Item.itemsList.length;i++){Item t=Item.itemsList[i];if(t==null)continue;
      if(!first)o.append(",\n");first=false;
      o.append("{\"id\":"+i+",\"class\":"+q(t.getClass().getSimpleName())+",\"name\":"+q(t.getItemName())+",\"max_stack\":"+t.getItemStackLimit()+",\"max_damage\":"+t.getMaxDamage()+",\"subtypes\":"+t.getHasSubtypes()+",\"full3d\":"+t.isFull3D());
      int icon;try{icon=t.getIconFromDamage(0);}catch(Throwable e){icon=-1;}o.append(",\"icon\":"+icon);
      if(t instanceof ItemFood){ItemFood f=(ItemFood)t;o.append(",\"heal\":"+get(f,"healAmount")+",\"saturation\":"+get(f,"saturationModifier","field_35427_a","field_35425_b")+",\"meat\":"+get(f,"isWolfsFavoriteMeat"));}
      try{o.append(",\"use\":"+q(""+call(t,"getItemUseAction",new ItemStack(t)))+",\"duration\":"+call(t,"getMaxItemUseDuration",new ItemStack(t)));}catch(Throwable e){}
      o.append(",\"container\":"+(t.getContainerItem()==null?0:t.getContainerItem().shiftedIndex)+"}");}
    o.append("],\n\"recipes\":[\n");first=true;
    for(Object r:CraftingManager.getInstance().getRecipeList()){if(!first)o.append(",\n");first=false;
      if(r instanceof ShapedRecipes){ItemStack[] in=null;int w=0,h=0;int ints=0;for(Field f:ShapedRecipes.class.getDeclaredFields()){f.setAccessible(true);if(f.getType()==ItemStack[].class)in=(ItemStack[])f.get(r);if(f.getName().equals("recipeWidth"))w=f.getInt(r);if(f.getName().equals("recipeHeight"))h=f.getInt(r);}
        o.append("{\"w\":"+w+",\"h\":"+h+",\"in\":[");for(int k=0;k<in.length;k++)o.append((k>0?",":"")+stack(in[k]));}
      else{o.append("{\"w\":0,\"h\":0,\"in\":[");List l=(List)get(r,"recipeItems");for(int k=0;k<l.size();k++)o.append((k>0?",":"")+stack((ItemStack)l.get(k)));}
      o.append("],\"out\":"+stack(((IRecipe)r).getRecipeOutput())+"}");}
    o.append("],\n\"smelting\":[");first=true;
    for(Object e:FurnaceRecipes.smelting().getSmeltingList().entrySet()){Map.Entry m=(Map.Entry)e;if(!first)o.append(",");first=false;o.append("["+m.getKey()+","+stack((ItemStack)m.getValue())+"]");}
    o.append("],\n\"tools\":[");first=true;
    for(int i=256;i<Item.itemsList.length;i++){Item t=Item.itemsList[i];if(t==null)continue;for(int k=1;k<256;k++){Block b=Block.blocksList[k];if(b==null)continue;float v=t.getStrVsBlock(new ItemStack(t),b);boolean h=t.canHarvestBlock(b);if(v==1f&&!h)continue;if(!first)o.append(",");first=false;o.append("["+i+","+k+","+v+","+h+"]");}}
    o.append("],\n\"by_hand\":[");first=true;for(int k=1;k<256;k++){Block b=Block.blocksList[k];if(b==null)continue;if(!first)o.append(",");first=false;o.append("["+k+","+b.blockMaterial.getIsHarvestable()+"]");}
    o.append("],\n\"fire\":[");first=true;int[] f1=(int[])get(Block.fire,"chanceToEncourageFire"),f2=(int[])get(Block.fire,"abilityToCatchFire");for(int k=1;k<256;k++)if(f1[k]+f2[k]>0){if(!first)o.append(",");first=false;o.append("["+k+","+f1[k]+","+f2[k]+"]");}
    o.append("],\n\"damage\":[");first=true;for(int i=256;i<Item.itemsList.length;i++){Item t=Item.itemsList[i];if(t==null)continue;int d=t.getDamageVsEntity(null);if(d==1)continue;if(!first)o.append(",");first=false;o.append("["+i+","+d+"]");}
    o.append("]}\n");
    java.nio.file.Files.write(java.nio.file.Paths.get(a[2]),o.toString().getBytes("UTF-8"));
  }
}
