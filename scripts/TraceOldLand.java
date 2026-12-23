package net.minecraft.src;
import java.lang.reflect.*;
import java.util.*;
import java.io.*;
/** Runs the game's own World over an n by n square of chunks. Args: version seed cx0 cz0 n features out. */
public class Land {
  static Field f(Class c,String n){for(;c!=null;c=c.getSuperclass())try{Field f=c.getDeclaredField(n);f.setAccessible(true);return f;}catch(NoSuchFieldException e){}return null;}
  static Field ofType(Class c,Class t){for(;c!=null;c=c.getSuperclass())for(Field f:c.getDeclaredFields())if(f.getType()==t){f.setAccessible(true);return f;}return null;}
  public static void main(final String[] a)throws Exception{
    Thread t=new Thread(null,new Runnable(){public void run(){try{go(a);}catch(Throwable e){e.printStackTrace();System.exit(1);}}},"land",1L<<30);t.start();t.join();
  }
  static World world(String v,long seed,boolean features)throws Exception{
    if(v.startsWith("a")){
      Constructor c=World.class.getConstructor(String.class,WorldProvider.class,long.class);
      return (World)c.newInstance("x",WorldProvider.class.newInstance(),seed);
    }
    Class ws=Class.forName("net.minecraft.src.WorldSettings"),sh=Class.forName("net.minecraft.src.SaveHandler"),ish=Class.forName("net.minecraft.src.ISaveHandler");
    Object s;try{s=ws.getConstructor(long.class,int.class,boolean.class,boolean.class).newInstance(seed,0,features,false);}catch(NoSuchMethodException e){s=ws.getConstructor(long.class,int.class,boolean.class).newInstance(seed,0,features);}
    Object h=sh.getConstructor(File.class,String.class,boolean.class).newInstance(new File("run"),"w"+System.nanoTime(),false);
    Object p=WorldProvider.class.getMethod("getProviderForDimension",int.class).invoke(null,0);
    return (World)World.class.getConstructor(ish,String.class,WorldProvider.class,ws).newInstance(h,"x",p,s);
  }
  static void go(String[] a)throws Exception{
    final long seed=Long.parseLong(a[1]);int x0=Integer.parseInt(a[2]),z0=Integer.parseInt(a[3]),n=Integer.parseInt(a[4]);
    final World w=world(a[0],seed,a[5].equals("1"));
    Field pf=ofType(World.class,IChunkProvider.class);final Object prov=pf.get(w);
    Field lf=ofType(prov.getClass(),IChunkLoader.class);lf.set(prov,null);
    Field in=ofType(prov.getClass(),IChunkProvider.class);final Object gen=in.get(prov);
    if(!a[0].startsWith("a")){
      // Each big tree draws its own height, as the client's do.
      Object[] list=(Object[])f(Class.forName("net.minecraft.src.BiomeGenBase"),a[0].startsWith("b")?"field_35486_a":"biomeList").get(null);
      for(Object b:list)if(b!=null){Field bf=ofType(b.getClass(),WorldGenBigTree.class);bf.set(b,new Fresh());}
    }
    Object proxy=Proxy.newProxyInstance(Land.class.getClassLoader(),new Class[]{IChunkProvider.class},new InvocationHandler(){public Object invoke(Object p,Method m,Object[] v)throws Throwable{
      if(m.getName().equals("populate")){int cx=(Integer)v[1],cz=(Integer)v[2];Random r=new Random(seed);long l1=r.nextLong()/2L*2L+1L,l2=r.nextLong()/2L*2L+1L;
        w.rand.setSeed((cx*l1+cz*l2)^seed^0x5DEECE66L);}
      try{return m.invoke(gen,v);}catch(InvocationTargetException e){throw e.getCause();}}});
    in.set(prov,proxy);
    Method light=null;for(Method m:World.class.getMethods())if(m.getName().equals("updatingLighting")||m.getName().equals("func_6465_g"))light=m;
    if(light==null)System.err.println("no light method");
    for(int x=x0;x<x0+n;x++)for(int z=z0;z<z0+n;z++){((IChunkProvider)prov).provideChunk(x,z);if(light!=null)while((Boolean)light.invoke(w)){}}
    DataOutputStream o=new DataOutputStream(new BufferedOutputStream(new FileOutputStream(a[6])));
    for(int x=x0;x<x0+n;x++)for(int z=z0;z<z0+n;z++){Chunk c=((IChunkProvider)prov).provideChunk(x,z);
      if(!c.isTerrainPopulated)continue;
      o.writeInt(x);o.writeInt(z);
      byte[] b=new byte[32768],m=new byte[32768];
      for(int i=0;i<32768;i++){b[i]=(byte)c.getBlockID(i>>11,i&127,i>>7&15);m[i]=(byte)c.getBlockMetadata(i>>11,i&127,i>>7&15);}
      o.write(b);o.write(m);
      Map te=(Map)f(Chunk.class,"chunkTileEntityMap").get(c);List<String> l=new ArrayList<String>();
      for(Object e:te.values()){TileEntity q=(TileEntity)e;String s=q.getClass().getSimpleName()+" "+q.xCoord+" "+q.yCoord+" "+q.zCoord;
        if(q instanceof TileEntityMobSpawner){Field mf=ofType(TileEntityMobSpawner.class,String.class);s+=" "+mf.get(q);}
        if(q instanceof IInventory){IInventory v=(IInventory)q;for(int i=0;i<v.getSizeInventory();i++){ItemStack k=v.getStackInSlot(i);if(k!=null)s+=" "+i+"="+k.itemID+":"+k.stackSize+":"+damage(k);}}
        l.add(s);}
      Collections.sort(l);StringBuilder sb=new StringBuilder();for(String s:l)sb.append(s).append('\n');byte[] tb=sb.toString().getBytes("UTF-8");o.writeInt(tb.length);o.write(tb);
    }
    o.close();System.out.println("ok");System.exit(0);
  }
  static class Fresh extends WorldGenBigTree {
    static Field limit;
    Fresh(){super(FRESH);}
    public boolean generate(World w,Random r,int x,int y,int z){try{limit().setInt(this,0);}catch(Exception e){throw new RuntimeException(e);}return super.generate(w,r,x,y,z);}
    static Field limit(){if(limit==null)for(String n:new String[]{"heightLimit","field_878_e"}){limit=f(WorldGenBigTree.class,n);if(limit!=null)break;}return limit;}
  }
  static final boolean FRESH=false;
  static int damage(ItemStack k){for(String n:new String[]{"getItemDamage","itemDamage","itemDmg","itemDamageForDisplay"}){Field q=f(ItemStack.class,n);if(q!=null)try{return q.getInt(k);}catch(Exception e){}}try{return (Integer)ItemStack.class.getMethod("getItemDamage").invoke(k);}catch(Exception e){return -1;}}
}
