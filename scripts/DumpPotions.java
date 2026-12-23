package net.minecraft.src;
import java.lang.reflect.*;
import java.util.*;
public class DumpPotions {
  static long h; static java.io.PrintWriter out;
  static void put(int v){ for(int i=0;i<4;i++){ h^=(v>>>(8*i))&255; h*=0x100000001b3L; } }
  static void put(String s)throws Exception{ for(byte b:s.getBytes("UTF-8")){ h^=b&255; h*=0x100000001b3L; } h^=10; h*=0x100000001b3L; }
  static void start(){ h=0xcbf29ce484222325L; }
  static void end(String n){ System.out.println("\""+n+"\": \""+String.format("%016x",h)+"\","); }
  public static void main(String[] a)throws Exception{
    out=new java.io.PrintWriter(a[0],"UTF-8");
    Object blocks=Block.blocksList[1]; ItemPotion p=Item.potion;
    TreeSet<Integer> colours=new TreeSet<Integer>(); TreeSet<String> kinds=new TreeSet<String>();
    start(); for(int d=0;d<32768;d++){ List l=PotionHelper.func_40360_b(d,false); StringBuilder s=new StringBuilder(); put(l==null?-1:l.size()); if(l!=null)for(Object o:l){PotionEffect e=(PotionEffect)o;put(e.getPotionID());put(e.getDuration());put(e.getAmplifier());s.append(e.getPotionID()+":"+e.getDuration()+":"+e.getAmplifier()+" ");} out.println("E "+d+" "+s);} end("effects");
    start(); for(int d=0;d<32768;d++){ int c=PotionHelper.func_40358_a(d,false); put(c); colours.add(c); out.println("C "+d+" "+c);} end("colours");
    start(); for(int d=0;d<32768;d++){ put(PotionHelper.func_40352_a(d)); put(p.getIconFromDamage(d)); put(p.func_40432_e(d)?1:0);} end("prefixes");
    start(); for(int d=0;d<32768;d++){ ItemStack s=new ItemStack(p,1,d); String n=p.func_40397_d(s); put(n); List t=new ArrayList(); p.func_40404_a(s,t); put(t.size()); for(Object o:t)put((String)o); out.println("N "+d+" "+n+" "+t);} end("names");
    Field items=TileEntityBrewingStand.class.getDeclaredField("field_40058_a"),time=TileEntityBrewingStand.class.getDeclaredField("field_40056_b"),shown=TileEntityBrewingStand.class.getDeclaredField("field_40057_c");
    Method can=TileEntityBrewingStand.class.getDeclaredMethod("func_40050_o"),brew=TileEntityBrewingStand.class.getDeclaredMethod("func_40052_p");
    items.setAccessible(true);time.setAccessible(true);shown.setAccessible(true);can.setAccessible(true);brew.setAccessible(true);
    StringBuilder ing=new StringBuilder();
    for(int i=0;i<Item.itemsList.length;i++){ Item it=Item.itemsList[i]; if(it==null||!it.func_40406_n())continue;
      ing.append(i+" "+it.func_40405_m()+" container="+it.hasContainerItem()+"; ");
      start(); int brews=0;
      for(int d=0;d<32768;d++){ put(PotionHelper.func_40356_a(d,it.func_40405_m()));
        TileEntityBrewingStand t=new TileEntityBrewingStand(); ItemStack[] s=(ItemStack[])items.get(t); s[0]=new ItemStack(p,1,d); s[3]=new ItemStack(it,2,0);
        boolean c=(Boolean)can.invoke(t); brew.invoke(t); put(c?1:0); put(s[0].getItemDamage()); put(s[3]==null?0:s[3].stackSize); if(c)brews++;
        if(d<64)out.println("B "+i+" "+d+" "+c+" "+s[0].getItemDamage()); }
      end("brewing "+i); }
    TileEntityBrewingStand t=new TileEntityBrewingStand(); ItemStack[] s=(ItemStack[])items.get(t); s[0]=new ItemStack(p,1,0); s[3]=new ItemStack(Item.itemsList[372],1,0); shown.setInt(t,1);
    int n=0; t.updateEntity(); int first=time.getInt(t); n++; while(s[0].getItemDamage()==0){t.updateEntity();n++;} 
    System.out.println("time "+first+" ticks "+n+" gives "+s[0].getItemDamage());
    System.out.println("ingredients "+ing); System.out.println("colours "+colours.size()+" "+colours);
    for(int d=0;d<32768;d++){List l=PotionHelper.func_40360_b(d,false); String k=""; if(l!=null)for(Object o:l){PotionEffect e=(PotionEffect)o;k+=e.getPotionID()+"."+e.getAmplifier()+" ";} kinds.add(k);} System.out.println("kinds "+kinds.size()+" "+kinds);
    NBTTagCompound tag=new NBTTagCompound(); t.writeToNBT(tag); System.out.println("tile id "+tag.getString("id")+" keys "+tag.func_28110_c());
    out.close();
  }
}
